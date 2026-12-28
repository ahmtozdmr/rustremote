// What the SFTP panel puts into the queue of transfers.
import { ask } from "@tauri-apps/plugin-dialog";
import { useSyncExternalStore } from "react";
import { api, errorCode, errorText, joinRemote, type OverwritePolicy } from "./api";
import { isSpecial, type FileEntry } from "./fileList";
import { COMPUTER, serverPlace, type Place } from "./filePlace";
import { newMemory, readTree, sendBatch, type Batch, type Source, type Target } from "./fileTransfer";
import { t } from "./i18n";
import { localJoin } from "./localNames";
import { sftpQueue, type Attempt, type Job, type JobSpec } from "./sftpQueue";

const LOST = new Set(["disconnected", "session_not_found", "copy_source_lost", "copy_target_lost"]);
const lost = (reason: unknown) => LOST.has(errorCode(reason) ?? "");

sftpQueue.use({
  pause: (job, paused) => void api.sftpPause(job, paused).catch(() => undefined),
  end: api.sftpEndJob,
  open: api.sftpOpen,
  isLost: lost,
  text: errorText,
});

export const useSftpJobs = (): readonly Job[] => useSyncExternalStore(sftpQueue.subscribe, sftpQueue.list);

/** One question for all files that are there already. */
async function mayOverwrite(policy: OverwritePolicy, paths: string[]): Promise<boolean> {
  if (policy !== "ask") return policy === "overwrite";
  return ask(t("sftp.exists_many", { n: paths.length, name: paths[0] }), { title: "RustRemote", kind: "warning", okLabel: t("sftp.overwrite"), cancelLabel: t("sftp.skip") });
}

type Where = Pick<JobSpec, "tab" | "otherTab" | "writes" | "dir" | "label">;

/** One file, whose place at the target is settled. */
export function queueFile(where: Where, send: (attempt: Attempt, part: string) => Promise<number>) {
  sftpQueue.add({ ...where, run: async (attempt) => ({ bytes: await send(attempt, "") }) });
}

type BatchTarget<S> = Omit<Target<S>, "mayOverwrite" | "lost" | "send"> & {
  send(...args: Parameters<Target<S>["send"]>): Promise<unknown>;
};

/** Files and folders as one transfer. `read` is asked again only when the person wants another try. */
export function queueBatch<S>(where: Where, policy: OverwritePolicy, read: (attempt: Attempt) => Promise<Batch<S>>, target: (attempt: Attempt) => BatchTarget<S>) {
  const memory = newMemory<S>();
  let batch: Batch<S> | null = null;
  sftpQueue.add({
    ...where,
    async run(attempt) {
      batch ??= await read(attempt);
      const result = await sendBatch(batch, { ...target(attempt), lost, mayOverwrite: (paths) => mayOverwrite(policy, paths) }, attempt.report, attempt.signal, memory);
      if (result.first) {
        throw new Error(t("sftp.batch_failed", { sent: result.sent, failed: result.failed, name: result.first.path, reason: errorText(result.first.reason) }));
      }
      return { bytes: result.bytes, skipped: result.skipped, links: result.links };
    },
    again() {
      batch = null;
      memory.plan = null;
    },
  });
}

/** Into the folder `dir` of the server of tab `tab`. */
export function serverTarget<S>(tab: string, dir: string, send: (attempt: Attempt, ...args: Parameters<Target<S>["send"]>) => Promise<unknown>) {
  return (attempt: Attempt): BatchTarget<S> => ({
    at: (path) => (path ? joinRemote(dir, path) : dir),
    ensureDir: (path) => api.sftpEnsureDir(attempt.session(tab), path),
    fileNames: async (path) => (await api.sftpList(attempt.session(tab), path)).filter((e) => !e.is_dir).map((e) => e.name),
    send: (...args) => send(attempt, ...args),
  });
}

/** The place over the connection an attempt has. */
const placeNow = (place: Place, attempt: Attempt) => (place.server ? serverPlace(place.server.tabKey, place.server.title, attempt.session(place.server.tabKey)) : COMPUTER);

/** Copy files and folders from one place to another, one of them the server of `tab`. */
export function queueCopy(tab: string, label: string, policy: OverwritePolicy, chosen: FileEntry[], from: Place, to: Place, dir: string) {
  const other = [from, to].map((place) => place.server?.tabKey).find((key) => key && key !== tab);
  const where = { tab, otherTab: other, writes: to.server?.tabKey ?? null, dir, label };
  const send = ({ job, session }: Attempt, source: string, target: string, name: string, part: string, sent: (bytes: number) => void, signal: AbortSignal) => {
    const file = { job, part };
    const report = (p: { transferred: number }) => sent(p.transferred);
    if (!from.server) return api.sftpUpload(session(to.server!.tabKey), source, target, file, report, signal);
    if (!to.server) return api.sftpDownload(session(from.server.tabKey), source, localJoin(target, name), file, report, signal);
    return api.sftpCopy(session(from.server.tabKey), source, session(to.server.tabKey), target, name, file, report, signal);
  };
  queueBatch<string>(
    where,
    policy,
    (attempt) => {
      const place = placeNow(from, attempt);
      const source: Source = {
        list: async (path) => (await place.list(path)).entries,
        stat: place.stat,
        // Files of this computer keep their names: the command takes them from the path.
        rename: from.server ? to.namer(dir) : undefined,
        special: new Error(t("sftp.special")),
        lost,
      };
      return readTree(chosen, source, attempt.signal);
    },
    (attempt) => {
      const place = placeNow(to, attempt);
      return {
        at: (path) => path.split("/").reduce((at, name) => (name ? place.join(at, name) : at), dir),
        ensureDir: place.ensureDir,
        fileNames: async (path) => (await place.list(path)).entries.filter((e) => !e.is_dir).map((e) => e.name),
        ignoresCase: place.ignoresCase(dir),
        send: (item, target, sent, signal, part) => send(attempt, item.source, target, item.name, part, sent, signal),
      };
    },
  );
}

/** A plain file, not a link or a device. */
export const isPlainFile = (entry: FileEntry) => !entry.is_dir && !entry.is_symlink && !isSpecial(entry);
