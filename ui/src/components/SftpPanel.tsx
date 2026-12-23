import { useCallback, useEffect, useRef, useState } from "react";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import {
  api,
  confirmDelete,
  errorText,
  formatBytes,
  joinRemote,
  parentRemote,
  type OverwritePolicy,
  type RemoteEntry,
  type RemoteText,
  type TransferProgress,
} from "../api";

import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { isFileName } from "../fileName";
import { readFolder, uploadFolder } from "../folderUpload";
import { t } from "../i18n";
import { transfers as registry } from "../transfers";
import { formatSize, idleRate, percent, startRate, updateRate, type Rate } from "../transferRate";
import { transferText } from "../transferText";
import ContextMenu, { type MenuItem } from "./ContextMenu";
import CopyButton from "./CopyButton";

export interface SftpPrefs {
  defaultLocalDir: string | null;
  showHidden: boolean;
  overwrite: OverwritePolicy;
}

interface Props {
  /** Tab the transfers belong to. */
  tabKey: string;
  sessionId: string;
  prefs: SftpPrefs;
  /** The file saved last in the editor; its row shows the new size. */
  savedFile: { path: string } | null;
  /** A file was read and is ready for the editor. */
  onEdit: (path: string, file: RemoteText) => void;
  onClose: () => void;
}

function localJoin(dir: string, name: string): string {
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir.endsWith(sep) ? `${dir}${name}` : `${dir}${sep}${name}`;
}

/** `files` is known for folders only. */
type Progress = TransferProgress & { files?: { done: number; total: number } };

interface Transfer {
  id: number;
  label: string;
  progress: Progress;
  rate: Rate;
  done: boolean;
  /** Stops the transfer. */
  stop: AbortController;
  stopping?: boolean;
  cancelled?: boolean;
  /** Files of a folder that were there already and stay as they are. */
  skipped?: number;
  error?: string;
}

let transferSeq = 0;

/** Until the size is known and nothing has arrived there is nothing to count. */
function progressText({ progress: { transferred, total, files }, rate }: Transfer): string {
  if (total === null && transferred === 0) return t("sftp.preparing");
  const text = transferText(transferred, total, rate);
  return files ? `${t("sftp.file_count", files)} \u00b7 ${text}` : text;
}


function baseName(path: string) {
  return path.split(/[\\/]/).pop() ?? path;
}

export default function SftpPanel({ tabKey, sessionId, prefs, savedFile, onEdit, onClose }: Props) {
  const [cwd, setCwd] = useState<string | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [entries, setEntries] = useState<RemoteEntry[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [transfers, setTransfers] = useState<Transfer[]>([]);
  const [dropHover, setDropHover] = useState(false);
  /** Name being typed for a new file; null while none is asked for. */
  const [newFile, setNewFile] = useState<{ name: string; error: string | null; busy: boolean } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; entry: RemoteEntry | null } | null>(null);
  /** File being read for the editor. */
  const [opening, setOpening] = useState<string | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const selectedRow = useRef<HTMLDivElement>(null);
  const cwdRef = useRef<string | null>(null);
  cwdRef.current = cwd;
  const entriesRef = useRef<RemoteEntry[]>([]);
  entriesRef.current = entries;
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;
  const shown = prefs.showHidden ? entries : entries.filter((e) => !e.name.startsWith("."));

  /** Apply the overwrite policy when `name` already exists in the current folder. */
  const mayWrite = useCallback(async (name: string): Promise<boolean> => {
    const exists = entriesRef.current.some((e) => e.name === name);
    if (!exists) return true;
    const policy = prefsRef.current.overwrite;
    if (policy === "overwrite") return true;
    if (policy === "skip") return false;
    return ask(t("sftp.exists", { name }), {
      title: "RustRemote",
      kind: "warning",
      okLabel: t("sftp.overwrite"),
      cancelLabel: t("sftp.skip"),
    });
  }, []);

  const load = useCallback(
    async (path: string, select: string | null = null) => {
      setLoading(true);
      try {
        const real = await api.sftpRealpath(sessionId, path);
        const list = await api.sftpList(sessionId, real);
        // The name was meant for the folder that was open.
        if (real !== cwdRef.current) setNewFile(null);
        setCwd(real);
        setPathInput(real);
        setEntries(list);
        setSelected(select);
        setError(null);
      } catch (err) {
        setError(errorText(err));
      } finally {
        setLoading(false);
      }
    },
    [sessionId],
  );

  useEffect(() => {
    api
      .sftpOpen(sessionId)
      .then((home) => load(home))
      .catch((err) => setError(errorText(err)));
  }, [sessionId, load]);

  const track = useCallback(
    async (label: string, run: (onProgress: (p: Progress) => void, signal: AbortSignal, note: (patch: Pick<Transfer, "skipped">) => void) => Promise<number>, refresh: boolean) => {
      const id = ++transferSeq;
      const stop = new AbortController();
      setTransfers((prev) => [...prev, { id, label, stop, progress: { transferred: 0, total: null }, rate: startRate(Date.now()), done: false }]);
      const update = (patch: Partial<Transfer>) =>
        setTransfers((prev) => prev.map((t) => (t.id === id ? { ...t, ...patch } : t)));
      try {
        stop.signal.addEventListener("abort", () => update({ stopping: true }));
        const onProgress = (progress: Progress) =>
          setTransfers((prev) => prev.map((t) => (t.id === id ? { ...t, progress, rate: updateRate(t.rate, progress.transferred, Date.now()) } : t)));
        const bytes = await registry.run(tabKey, "sftp", stop, (signal) => run(onProgress, signal, update));
        update({ done: true, progress: { transferred: bytes, total: bytes } });
        if (refresh && cwdRef.current) await load(cwdRef.current);
      } catch (err) {
        if (!stop.signal.aborted) {
          update({ done: true, error: errorText(err) });
          return;
        }
        update({ done: true, cancelled: true });
      }
      setTimeout(() => setTransfers((prev) => prev.filter((t) => t.id !== id)), 4000);
    },
    [load, tabKey],
  );

  // A stalled transfer sends no news: its old speed must not stay on screen.
  const running = transfers.some((item) => !item.done);
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => {
      const now = Date.now();
      setTransfers((prev) => prev.map((item) => (item.done ? item : { ...item, rate: idleRate(item.rate, now) })));
    }, 2000);
    return () => window.clearInterval(timer);
  }, [running]);

  const uploadPaths = useCallback(
    (paths: string[]) => {
      const dir = cwdRef.current;
      if (!dir) return;
      void (async () => {
        for (const local of paths) {
          const name = baseName(local);
          if (!(await mayWrite(name))) continue;
          void track(`↑ ${name}`, (p, signal) => api.sftpUpload(sessionId, local, dir, p, signal), true);
        }
      })();
    },
    [sessionId, track, mayWrite],
  );

  const uploadDroppedFolder = useCallback(
    async (entry: FileSystemDirectoryEntry, dir: string) => {
      await track(
        `\u2191 ${entry.name}/`,
        async (onProgress, signal, note) => {
          const folder = await readFolder(entry, signal);
          const result = await uploadFolder(
            folder,
            dir,
            {
              ensureDir: (path) => api.sftpEnsureDir(sessionId, path),
              fileNames: async (path) => (await api.sftpList(sessionId, path)).filter((e) => !e.is_dir).map((e) => e.name),
              mayOverwrite: async (paths) => {
                const policy = prefsRef.current.overwrite;
                if (policy !== "ask") return policy === "overwrite";
                return ask(t("sftp.exists_many", { n: paths.length, name: paths[0] }), {
                  title: "RustRemote",
                  kind: "warning",
                  okLabel: t("sftp.overwrite"),
                  cancelLabel: t("sftp.skip"),
                });
              },
              send: (file, to, sent, stop) => api.sftpUploadFile(sessionId, file, to, (p) => sent(p.transferred), stop),
            },
            onProgress,
            signal,
          );
          if (result.first) {
            throw new Error(t("sftp.folder_failed", { sent: result.sent, failed: result.failed, name: result.first.path, reason: errorText(result.first.reason) }));
          }
          note({ skipped: result.skipped });
          return result.bytes;
        },
        false,
      );
      // Also after a failure or a stop: part of the folder may have arrived.
      if (mounted.current && cwdRef.current === dir) await load(dir);
    },
    [sessionId, track, load],
  );

  // Files dropped from Explorer arrive as HTML5 `File`s (the window's native
  // file-drop handler is off so in-page drag & drop works on WebView2).
  const uploadFiles = useCallback(
    (items: DataTransferItemList) => {
      const dir = cwdRef.current;
      if (!dir) return;
      for (const item of Array.from(items)) {
        if (item.kind !== "file") continue;
        const entry = item.webkitGetAsEntry?.();
        if (entry?.isDirectory) {
          void uploadDroppedFolder(entry as FileSystemDirectoryEntry, dir);
          continue;
        }
        const file = item.getAsFile();
        if (!file) continue;
        void mayWrite(file.name).then((ok) => {
          if (ok) void track(`↑ ${file.name}`, (p, signal) => api.sftpUploadFile(sessionId, file, dir, p, signal), true);
        });
      }
    },
    [sessionId, track, mayWrite, uploadDroppedFolder],
  );

  const sel = entries.find((e) => e.path === selected) ?? null;

  async function act(action: () => Promise<void>) {
    try {
      await action();
      if (cwd) await load(cwd);
    } catch (err) {
      setError(errorText(err));
    }
  }

  const newFileOpen = newFile !== null;
  useEscape(ESC.dialog, () => setNewFile(null), newFileOpen);
  const closeMenu = useCallback(() => setMenu(null), []);
  const askNewFile = () => setNewFile({ name: "", error: null, busy: false });
  function newFolder() {
    const name = window.prompt(t("sftp.folder_name"));
    if (name && cwd) void act(() => api.sftpMkdir(sessionId, joinRemote(cwd, name)));
  }

  async function createFile(e: React.FormEvent) {
    e.preventDefault();
    if (!newFile || newFile.busy || !cwd) return;
    const { name } = newFile;
    if (!isFileName(name)) {
      setNewFile({ ...newFile, error: t("error.invalid_file_name") });
      return;
    }
    setNewFile({ name, error: null, busy: true });
    const path = joinRemote(cwd, name);
    try {
      await api.sftpCreateFile(sessionId, path);
    } catch (err) {
      // Stays open with the name, so it can be corrected.
      setNewFile((now) => now && { ...now, error: errorText(err), busy: false });
      return;
    }
    setNewFile(null);
    if (cwdRef.current === cwd) await load(cwd, path);
  }

  // A file that was just created may be anywhere in a long list.
  // In braces: newer WebView2 versions return a promise from scrollIntoView, and
  // React would call whatever an effect returns as its cleanup function.
  useEffect(() => {
    selectedRow.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  async function download(entry: RemoteEntry) {
    const dir = prefsRef.current.defaultLocalDir;
    const local = await save({ defaultPath: dir ? localJoin(dir, entry.name) : entry.name });
    if (!local) return;
    void track(`↓ ${entry.name}`, (p, signal) => api.sftpDownload(sessionId, entry.path, local, p, signal), false);
  }

  async function edit(entry: RemoteEntry) {
    if (opening) return;
    setOpening(entry.name);
    setError(null);
    try {
      const file = await api.sftpReadText(sessionId, entry.path);
      if (mounted.current) onEdit(entry.path, file);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setOpening(null);
    }
  }
  useEffect(() => {
    if (savedFile && cwdRef.current && parentRemote(savedFile.path) === cwdRef.current) void load(cwdRef.current, savedFile.path);
  }, [savedFile, load]);

  function rename(entry: RemoteEntry) {
    if (!cwd) return;
    const name = window.prompt(t("sftp.new_name"), entry.name);
    if (name && name !== entry.name) void act(() => api.sftpRename(sessionId, entry.path, joinRemote(cwd, name)));
  }

  async function remove(entry: RemoteEntry) {
    if (await confirmDelete(t("sftp.delete_confirm", { name: entry.name }))) void act(() => api.sftpRemove(sessionId, entry.path, entry.is_dir));
  }

  function rowMenu(entry: RemoteEntry): (MenuItem | "separator")[] {
    return [
      ...(entry.is_dir
        ? [{ label: t("sftp.open_folder"), run: () => void load(entry.path) }]
        : [
            { label: t("sftp.edit"), disabled: opening !== null, run: () => void edit(entry) },
            { label: t("sftp.download"), run: () => void download(entry) },
          ]),
      "separator",
      { label: t("sftp.rename"), run: () => rename(entry) },
      { label: t("common.delete"), danger: true, run: () => void remove(entry) },
    ];
  }

  async function pickUpload() {
    const picked = await open({ multiple: true, directory: false, defaultPath: prefsRef.current.defaultLocalDir ?? undefined });
    if (!picked) return;
    uploadPaths(Array.isArray(picked) ? picked : [picked]);
  }

  const btn = "rounded px-2 py-1 hover:bg-slate-800 disabled:opacity-40";
  return (
    <div
      className={`relative flex h-full w-[26rem] flex-col border-l border-slate-800 bg-slate-900 text-sm ${dropHover ? "ring-2 ring-inset ring-sky-500" : ""}`}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setDropHover(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropHover(false);
      }}
      onDrop={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        setDropHover(false);
        uploadFiles(e.dataTransfer.items);
      }}
    >
      <div className="flex items-center gap-1 border-b border-slate-800 p-1.5">
        <span className="px-1 font-semibold text-teal-400">SFTP</span>
        <button className={btn} title={t("sftp.up")} disabled={!cwd || cwd === "/"} onClick={() => cwd && void load(parentRemote(cwd))}>⬆</button>
        <button className={btn} title={t("sftp.refresh")} disabled={!cwd} onClick={() => cwd && void load(cwd)}>⟳</button>
        <button className={btn} title={t("sftp.new_folder")} disabled={!cwd} onClick={newFolder}>+📁</button>
        <button className={btn} title={t("sftp.new_file")} aria-label={t("sftp.new_file")} disabled={!cwd} onClick={askNewFile}>+📄</button>
        <button className={btn} title={t("sftp.upload")} disabled={!cwd} onClick={() => void pickUpload()}>⇪</button>
        <button className={btn} title={t("sftp.download")} disabled={!sel || sel.is_dir} onClick={() => sel && void download(sel)}>⇩</button>
        <button className={btn} title={t("sftp.rename")} disabled={!sel} onClick={() => sel && rename(sel)}>✎</button>
        <button className={btn} title={t("common.delete")} disabled={!sel} onClick={() => sel && void remove(sel)}>🗑</button>
        <button className={`${btn} ml-auto`} title={t("sftp.close_panel")} onClick={onClose}>×</button>
      </div>
      <form
        className="border-b border-slate-800 p-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          void load(pathInput);
        }}
      >
        <input
          className="w-full rounded bg-slate-950 px-2 py-1 font-mono text-xs outline-none focus:ring-1 focus:ring-sky-500"
          value={pathInput}
          onChange={(e) => setPathInput(e.target.value)}
        />
      </form>
      {error && (
        <div className="flex bg-red-950 px-2 py-1 text-xs text-red-300">
          <span className="mr-auto select-text">{error}</span>
          <CopyButton text={error} />
          <button onClick={() => setError(null)}>×</button>
        </div>
      )}
      {opening && <p role="status" className="border-b border-slate-800 px-2 py-1 text-xs text-slate-400">{t("sftp.opening", { name: opening })}</p>}
      {newFile && (
        <form className="border-b border-slate-800 p-1.5" onSubmit={(e) => void createFile(e)}>
          <div className="flex items-center gap-1">
            <span className="w-4">📄</span>
            <input
              autoFocus
              spellCheck={false}
              className="min-w-0 flex-1 rounded bg-slate-950 px-2 py-1 text-xs outline-none ring-1 ring-sky-500"
              placeholder={t("sftp.file_name")}
              aria-label={t("sftp.file_name")}
              readOnly={newFile.busy}
              value={newFile.name}
              onChange={(e) => setNewFile({ name: e.target.value, error: null, busy: false })}
            />
            <button type="submit" className="rounded bg-sky-600 px-2 py-1 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-40" disabled={newFile.busy || !newFile.name.trim()}>
              {t("sftp.create")}
            </button>
            <button type="button" className={btn} title={t("common.close")} aria-label={t("common.close")} onClick={() => setNewFile(null)}>×</button>
          </div>
          {newFile.error && <p role="alert" className="mt-1 select-text px-1 text-xs text-red-400">{newFile.error}</p>}
          {!prefs.showHidden && newFile.name.startsWith(".") && isFileName(newFile.name) && <p className="mt-1 px-1 text-xs text-slate-400">{t("sftp.hidden_note")}</p>}
        </form>
      )}
      <div
        className={`flex-1 overflow-y-auto ${loading ? "opacity-60" : ""}`}
        onContextMenu={(e) => {
          e.preventDefault();
          // Rows open their own menu.
          if (cwd && !(e.target as HTMLElement).closest("[data-entry]")) setMenu({ x: e.clientX, y: e.clientY, entry: null });
        }}
      >
        {shown.map((entry) => (
          <div
            key={entry.path}
            data-entry
            ref={selected === entry.path ? selectedRow : undefined}
            onClick={() => setSelected(entry.path)}
            onContextMenu={(e) => {
              e.preventDefault();
              setSelected(entry.path);
              setMenu({ x: e.clientX, y: e.clientY, entry });
            }}
            onDoubleClick={() => (entry.is_dir ? void load(entry.path) : void download(entry))}
            className={`flex cursor-pointer items-center gap-2 px-2 py-0.5 ${
              selected === entry.path ? "bg-sky-900/60" : "hover:bg-slate-800"
            }`}
          >
            <span className="w-4">{entry.is_dir ? "📁" : entry.is_symlink ? "🔗" : "📄"}</span>
            <span className="truncate">{entry.name}</span>
            <span className="ml-auto shrink-0 text-xs text-slate-500">{entry.is_dir ? "" : formatBytes(entry.size)}</span>
          </div>
        ))}
        {!loading && cwd && shown.length === 0 && <p className="p-3 text-xs text-slate-500">{t("sftp.empty")}</p>}
      </div>
      {transfers.length > 0 && (
        <div className="max-h-[40%] shrink-0 space-y-1 overflow-y-auto border-t border-slate-800 p-2">
          {transfers.map((item) => {
            const pct = percent(item.progress.transferred, item.progress.total);
            return (
              <div key={item.id} className="text-xs">
                <div className="flex">
                  <span className="mr-auto truncate">{item.label}</span>
                  {item.done && (
                    <span className={`ml-2 shrink-0 ${item.error ? "text-red-400" : "text-slate-400"}`}>
                      {item.error ? t("sftp.failed") : item.cancelled ? t("sftp.cancelled") : `${formatSize(item.progress.transferred)} \u00b7 ${t("sftp.done")}${item.skipped ? ` \u00b7 ${t("sftp.skipped", { n: item.skipped })}` : ""}`}
                    </span>
                  )}
                  {item.error && (
                    <button
                      type="button"
                      className="ml-2 shrink-0 rounded px-1 text-slate-500 hover:bg-slate-700 hover:text-slate-200"
                      title={t("common.close")}
                      aria-label={t("common.close")}
                      onClick={() => setTransfers((prev) => prev.filter((other) => other.id !== item.id))}
                    >
                      ×
                    </button>
                  )}
                  {!item.done && (
                    <button
                      type="button"
                      className="ml-2 shrink-0 rounded px-1 text-slate-500 hover:bg-slate-700 hover:text-red-400 disabled:opacity-40"
                      title={t("transfer.stop")}
                      aria-label={t("transfer.stop")}
                      disabled={item.stopping}
                      onClick={() => item.stop.abort()}
                    >
                      ×
                    </button>
                  )}
                </div>
                {!item.done && <p className="truncate tabular-nums text-slate-400">{item.stopping ? t("sftp.stopping") : progressText(item)}</p>}
                <div className="mt-0.5 h-1 rounded bg-slate-800">
                  <div
                    className={`h-1 rounded ${item.error ? "bg-red-500" : item.cancelled ? "bg-slate-600" : "bg-teal-500"}`}
                    style={{ width: `${item.done && !item.cancelled ? 100 : (pct ?? (item.progress.transferred > 0 ? 30 : 0))}%` }}
                  />
                </div>
                {item.error && <p className="select-text text-red-400">{item.error}</p>}
              </div>
            );
          })}
        </div>
      )}
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          items={menu.entry ? rowMenu(menu.entry) : [
            { label: t("sftp.menu_new_file"), run: askNewFile },
            { label: t("sftp.new_folder"), run: newFolder },
            "separator",
            { label: t("sftp.refresh"), run: () => cwd && void load(cwd) },
          ]}
          onClose={closeMenu}
        />
      )}
      {dropHover && (
        <div className="pointer-events-none absolute inset-0 z-20 flex items-center justify-center bg-sky-950/60 text-sky-200">
          {t("sftp.drop")}
        </div>
      )}
    </div>
  );
}
