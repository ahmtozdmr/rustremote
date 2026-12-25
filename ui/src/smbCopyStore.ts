// Copies between the shares of two servers. Outside their window, so they go on
// while that window is closed or the vault is locked.
import { useSyncExternalStore } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import type { Progress, Transfer } from "./components/TransferList";
import { api, errorText, type SmbCredentials, type Target } from "./api";
import { copies } from "./fileCopies";
import type { FileEntry } from "./fileList";
import type { Place } from "./filePlace";
import { readTree, sendBatch } from "./fileTransfer";
import { t } from "./i18n";
import { idleRate, startRate, updateRate } from "./transferRate";
import { transfers as registry } from "./transfers";

/** Stands for a tab where a copy needs one. */
export const SMB_COPY = "smb-copy";
/** How long a result without an error stays in the window. */
const RESULT_MS = 8000;

let list: readonly Transfer[] = [];
let seq = 0;
/** Counts up when files have arrived. */
let arrived = 0;
let windowOpen = false;
let idleTimer = 0;
const listeners = new Set<() => void>();

function set(next: readonly Transfer[]) {
  list = next;
  for (const listener of listeners) listener();
}
const patch = (id: number, change: (item: Transfer) => Transfer) => set(list.map((item) => (item.id === id ? change(item) : item)));
const running = () => list.some((item) => !item.done);
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export const useSmbCopies = () => useSyncExternalStore(subscribe, () => list);
export const useSmbArrived = () => useSyncExternalStore(subscribe, () => arrived);
export const dismissSmbCopy = (id: number) => set(list.filter((item) => item.id !== id));

/** The connections are closed when nobody needs them any more. */
function release() {
  if (!windowOpen && !running()) void api.smbFilesClose().catch(() => undefined);
}

export function smbWindow(open: boolean) {
  windowOpen = open;
  release();
}

/** Sign in to a host. The window may be closed before the answer is there. */
export async function smbSignIn(target: Target, creds: SmbCredentials | null) {
  try {
    return await api.smbFilesOpen(target, creds);
  } finally {
    release();
  }
}

/** A stalled copy sends no news: its old speed must not stay on screen. */
function watchIdle() {
  window.clearInterval(idleTimer);
  idleTimer = window.setInterval(() => {
    if (!running()) return window.clearInterval(idleTimer);
    const now = Date.now();
    set(list.map((item) => (item.done ? item : { ...item, rate: idleRate(item.rate, now) })));
  }, 2000);
}

/** Copy files and folders into the folder `dir` of another place. Never rejects: the list has the result. */
export async function smbCopy(chosen: FileEntry[], from: Place, to: Place, dir: string, titles: { from: string; to: string }): Promise<void> {
  const [first] = chosen;
  const name = `${first.name}${first.is_dir ? "\\" : ""}${chosen.length > 1 ? ` +${chosen.length - 1}` : ""}`;
  const label = `${name}: ${titles.from} \u2192 ${titles.to}`;
  const id = ++seq;
  const shown = `smb/${id}`;
  const stop = new AbortController();
  copies.start(shown, { tab: SMB_COPY, kind: "smb", label, arrow: "", files: null, transferred: 0, total: null }, Date.now());
  set([...list, { id, label, stop, progress: { transferred: 0, total: null }, rate: startRate(Date.now()), done: false }]);
  watchIdle();
  stop.signal.addEventListener("abort", () => {
    patch(id, (item) => ({ ...item, stopping: true }));
    copies.stopping(shown);
  });
  const onProgress = (progress: Progress) => {
    copies.progress(shown, { transferred: progress.transferred, total: progress.total, files: progress.files ?? null }, Date.now());
    patch(id, (item) => ({ ...item, progress, rate: updateRate(item.rate, progress.transferred, Date.now()) }));
  };
  try {
    const result = await registry.run(SMB_COPY, "smb", stop, async (signal) => {
      const batch = await readTree(chosen, { list: async (path) => (await from.list(path)).entries, stat: from.stat, rename: to.namer(dir), special: new Error(t("sftp.special")) }, signal);
      return sendBatch(
        batch,
        {
          at: (path) => path.split("/").reduce((at, part) => (part ? to.join(at, part) : at), dir),
          ensureDir: to.ensureDir,
          fileNames: async (path) => (await to.list(path)).entries.filter((entry) => !entry.is_dir).map((entry) => entry.name),
          ignoresCase: true,
          mayOverwrite: (paths) =>
            ask(t("sftp.exists_many", { n: paths.length, name: paths[0] }), { title: "RustRemote", kind: "warning", okLabel: t("sftp.overwrite"), cancelLabel: t("sftp.skip") }),
          send: (item, target, sent, signal) => api.smbFilesCopy(item.source, target, item.name, (p) => sent(p.transferred), signal),
        },
        onProgress,
        signal,
      );
    });
    if (result.first) throw new Error(t("sftp.batch_failed", { sent: result.sent, failed: result.failed, name: result.first.path, reason: errorText(result.first.reason) }));
    patch(id, (item) => ({ ...item, done: true, skipped: result.skipped, links: result.links, progress: { transferred: result.bytes, total: result.bytes } }));
    copies.end(shown, "done", Date.now());
  } catch (err) {
    if (stop.signal.aborted) {
      patch(id, (item) => ({ ...item, done: true, cancelled: true }));
      copies.remove(shown);
    } else {
      patch(id, (item) => ({ ...item, done: true, error: errorText(err) }));
      copies.end(shown, "failed", Date.now());
    }
  }
  // Also after a failure or a stop: a part may have arrived.
  arrived++;
  set(list);
  release();
  const mine = list.find((item) => item.id === id);
  if (mine && !mine.error) window.setTimeout(() => dismissSmbCopy(id), RESULT_MS);
}
