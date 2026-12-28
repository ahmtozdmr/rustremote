import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import {
  api,
  confirmDelete,
  errorText,
  joinRemote,
  parentRemote,
  type FolderBookmark,
  type LocalFolder,
  type OverwritePolicy,
  type RemoteEntry,
  type RemoteText,
} from "../api";

import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { keep, NOTHING, only, sortFiles, type FileEntry, type Picked } from "../fileList";
import { isFileName } from "../fileName";
import { COMPUTER, serverPlace, type Place, type Server } from "../filePlace";
import { readDropped, type Dropped } from "../fileTransfer";
import { compareFolders, pairKey, toCopy } from "../folderCompare";
import { addBookmark, bookmarksFor, removeBookmark } from "../bookmarks";
import { t } from "../i18n";
import { isWindowsPath, localJoin, localName, savesOnWindows } from "../localNames";
import { queueBatch, queueCopy, queueFile, serverTarget, useSftpJobs } from "../sftpJobs";
import { sftpQueue, unfinished, type Job } from "../sftpQueue";
import { SPEEDS, speedText } from "../sftpSpeed";
import AccessDialog from "./AccessDialog";
import CompareBar from "./CompareBar";
import ContextMenu, { type MenuItem } from "./ContextMenu";
import CopyButton from "./CopyButton";
import FileList, { dragType, type ListKey, type Sort } from "./FileList";
import LocalPane from "./LocalPane";
import TransferList, { type Transfer } from "./TransferList";

export interface SftpPrefs {
  defaultLocalDir: string | null;
  showHidden: boolean;
  overwrite: OverwritePolicy;
  /** KB per second for all transfers; 0 = no limit. */
  speedLimit: number;
  bookmarks: FolderBookmark[];
}

interface Props {
  /** Tab the transfers belong to. */
  tabKey: string;
  /** Name of the tab. */
  title: string;
  sessionId: string;
  /** Saved host of the tab, for its bookmarks. */
  hostId: string | null;
  /** The other open SSH tabs, to copy from and to. */
  servers: Server[];
  prefs: SftpPrefs;
  /** The file saved last in the editor; its row shows the new size. */
  savedFile: { path: string } | null;
  /** A file was read and is ready for the editor. */
  onEdit: (path: string, file: RemoteText) => void;
  onSpeedLimit: (kb: number) => void;
  onBookmarks: (next: FolderBookmark[]) => void;
  onClose: () => void;
}

/** Folder of each tab, for the time after it has connected again. */
const lastFolders = new Map<string, { session: string; path: string }>();
/** Server beside each tab, for the same reason. */
const lastBeside = new Map<string, Pick<Server, "tabKey" | "title">>();
const TWO_PANES = "rustremote.sftp.two_panes";
/** Names shown in a question before the rest is only counted. */
const NAMES_SHOWN = 8;

/** `site/ +2`: the first name and how many more there are. */
function labelOf(list: { name: string; is_dir: boolean }[]): string {
  const [first] = list;
  const name = first.is_dir ? `${first.name}/` : first.name;
  return list.length > 1 ? `${name} +${list.length - 1}` : name;
}

function baseName(path: string) {
  return path.split(/[\\/]/).pop() ?? path;
}

/** How the list shows a transfer of the queue. */
function toTransfer(job: Job): Transfer {
  return {
    id: job.id,
    label: job.label,
    progress: job.progress,
    rate: job.rate,
    done: !unfinished(job),
    stop: { abort: () => sftpQueue.cancel(job.id) },
    hold: job.held ? "paused" : job.phase === "lost" || (job.phase === "waiting" && job.offline) ? "lost" : job.phase === "waiting" ? "queued" : null,
    stopping: job.stopping,
    cancelled: job.phase === "cancelled",
    skipped: job.skipped,
    links: job.links,
    error: job.error ?? undefined,
  };
}

export default function SftpPanel({ tabKey, title, sessionId, hostId, servers, prefs, savedFile, onEdit, onSpeedLimit, onBookmarks, onClose }: Props) {
  const [cwd, setCwd] = useState<string | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [entries, setEntries] = useState<RemoteEntry[]>([]);
  const [picked, setPicked] = useState<Picked>(NOTHING);
  const pickedRef = useRef(picked);
  pickedRef.current = picked;
  const [sort, setSort] = useState<Sort>({ key: "name", down: false });
  /** This computer or a second server beside the server, over the terminal. */
  const [twoPanes, setTwoPanes] = useState(() => localStorage.getItem(TWO_PANES) === "1");
  /** Tab of the server beside; null for this computer. */
  const [beside, setBeside] = useState<Pick<Server, "tabKey" | "title"> | null>(() => {
    const last = lastBeside.get(tabKey);
    return last && servers.some((s) => s.tabKey === last.tabKey) ? last : null;
  });
  const besideKey = beside?.tabKey ?? null;
  const other = servers.find((s) => s.tabKey === besideKey);
  const otherSession = other?.sessionId ?? null;
  const otherTitle = other?.title ?? beside?.title ?? "";
  /** What the pane beside shows; null while that server is not connected. */
  const place = useMemo(
    () => (besideKey === null ? COMPUTER : otherSession === null ? null : serverPlace(besideKey, otherTitle, otherSession)),
    [besideKey, otherSession, otherTitle],
  );
  const here = useMemo(() => serverPlace(tabKey, title, sessionId), [tabKey, title, sessionId]);
  const [localFolder, setLocalFolder] = useState<LocalFolder | null>(null);
  const [localPicked, setLocalPicked] = useState<Picked>(NOTHING);
  const [localChanged, setLocalChanged] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const jobs = useSftpJobs().filter((job) => job.tab === tabKey);
  /** Files whose permissions are shown. */
  const [access, setAccess] = useState<FileEntry[] | null>(null);
  /** The two folders are compared. */
  const [comparing, setComparing] = useState(false);
  const [onlyDifferent, setOnlyDifferent] = useState(false);
  /** Answers of the comparison by content, by `pairKey`. */
  const [equal, setEqual] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [reading, setReading] = useState<{ done: number; total: number } | null>(null);
  const [compareError, setCompareError] = useState<string | null>(null);
  const readStop = useRef<AbortController | null>(null);
  /** Folder the pane beside is sent to. */
  const [besideGo, setBesideGo] = useState<{ path: string } | null>(null);
  const [dropHover, setDropHover] = useState(false);
  /** Name being typed for a new file; null while none is asked for. */
  const [newFile, setNewFile] = useState<{ name: string; error: string | null; busy: boolean } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; items: (MenuItem | "separator")[] } | null>(null);
  /** What the panel is busy with, such as reading a file for the editor. */
  const [busy, setBusy] = useState<string | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      readStop.current?.abort();
    };
  }, []);
  const cwdRef = useRef<string | null>(null);
  cwdRef.current = cwd;
  const entriesRef = useRef<RemoteEntry[]>([]);
  entriesRef.current = entries;
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;
  const localPath = localFolder?.path ?? null;
  const localEntries = localFolder?.entries;
  const comparison = useMemo(() => {
    if (!comparing || !twoPanes || !localEntries || localPath === null || !cwd) return null;
    const visible = (list: FileEntry[]) => list.filter((e) => prefs.showHidden || !e.name.startsWith("."));
    const windows = besideKey === null && isWindowsPath(localPath);
    return compareFolders(visible(localEntries), visible(entries), { nameOf: (name) => localName(name, windows), ignoresCase: windows }, equal);
  }, [comparing, twoPanes, localEntries, localPath, cwd, entries, prefs.showHidden, besideKey, equal]);
  const marks = comparison?.right;
  const shown = useMemo(
    () => sortFiles(entries.filter((e) => (prefs.showHidden || !e.name.startsWith(".")) && !(onlyDifferent && marks?.get(e.path) === "same")), sort.key, sort.down),
    [entries, prefs.showHidden, sort, onlyDifferent, marks],
  );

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
        const same = real === cwdRef.current;
        if (!same) setNewFile(null);
        lastFolders.set(tabKey, { session: sessionId, path: real });
        setCwd(real);
        setPathInput(real);
        setEntries(list);
        setPicked(select ? only(select) : same ? keep(list.map((e) => e.path), pickedRef.current) : NOTHING);
        setError(null);
        return true;
      } catch (err) {
        setError(errorText(err));
        return false;
      } finally {
        setLoading(false);
      }
    },
    [sessionId, tabKey],
  );

  useEffect(() => {
    void (async () => {
      const home = await api.sftpOpen(sessionId);
      // After a new connection the terminal starts over, but the person was here.
      const last = lastFolders.get(tabKey);
      const dir = last && last.session !== sessionId ? last.path : await api.sftpTerminalDir(sessionId).catch(() => null);
      if (!(dir && (await load(dir)))) await load(home);
    })().catch((err) => setError(errorText(err)));
  }, [sessionId, tabKey, load]);

  async function goToTerminal() {
    try {
      const dir = await api.sftpTerminalDir(sessionId);
      if (dir) await load(dir);
      else setError(t("sftp.no_terminal_dir"));
    } catch (err) {
      setError(errorText(err));
    }
  }

  // Files have arrived, or a part of them.
  useEffect(
    () =>
      sftpQueue.onEnded((job) => {
        if (job.writes === tabKey) {
          if (job.dir === cwdRef.current) void load(job.dir);
        } else if (job.tab === tabKey || job.writes === besideKey) setLocalChanged((n) => n + 1);
      }),
    [tabKey, besideKey, load],
  );

  /** Files and folders of this computer or of the server beside, into the open folder. */
  const uploadEntries = useCallback(
    async (chosen: FileEntry[], from: Place) => {
      const dir = cwdRef.current;
      if (!dir || chosen.length === 0) return;
      const { server } = from;
      const [first] = chosen;
      if (!server && chosen.length === 1 && !first.is_dir && !first.is_symlink) {
        if (await mayWrite(first.name))
          queueFile({ tab: tabKey, writes: tabKey, dir, label: `\u2191 ${first.name}` }, ({ job, session, report, signal }, part) => api.sftpUpload(session(tabKey), first.path, dir, { job, part }, report, signal));
        return;
      }
      const label = server ? `${labelOf(chosen)}: ${server.title} \u2192 ${title}` : `\u2191 ${labelOf(chosen)}`;
      queueCopy(tabKey, label, prefsRef.current.overwrite, chosen, from, here, dir);
    },
    [tabKey, title, here, mayWrite],
  );

  // Files dropped from Explorer arrive as HTML5 `File`s (the window's native
  // file-drop handler is off so in-page drag & drop works on WebView2).
  const uploadDropped = useCallback(
    (items: DataTransferItemList) => {
      const dir = cwdRef.current;
      if (!dir) return;
      // Read at once: the list is empty after the event.
      const dropped: Dropped[] = Array.from(items)
        .filter((item) => item.kind === "file")
        .map((item) => ({ entry: item.webkitGetAsEntry?.() ?? null, file: item.getAsFile() }))
        .filter(({ entry, file }) => entry?.isDirectory || file);
      const [first] = dropped;
      if (!first) return;
      if (dropped.length === 1 && first.file && !first.entry?.isDirectory) {
        const { file } = first;
        void mayWrite(file.name).then((ok) => {
          if (!ok) return;
          queueFile({ tab: tabKey, writes: tabKey, dir, label: `\u2191 ${file.name}` }, ({ job, session, offsets, report, signal }, part) => api.sftpUploadFile(session(tabKey), file, dir, { job, part }, offsets, report, signal));
        });
        return;
      }
      const label = labelOf(dropped.map(({ entry, file }) => ({ name: entry?.name ?? file?.name ?? "", is_dir: !!entry?.isDirectory })));
      queueBatch<File>(
        { tab: tabKey, writes: tabKey, dir, label: `\u2191 ${label}` },
        prefsRef.current.overwrite,
        ({ signal }) => readDropped(dropped, signal),
        serverTarget(tabKey, dir, ({ job, session, offsets }, item, to, sent, signal, part) =>
          api.sftpUploadFile(session(tabKey), item.source, to, { job, part }, offsets, (p) => sent(p.transferred), signal),
        ),
      );
    },
    [tabKey, mayWrite],
  );

  /** Files and folders of this server into a folder of this computer or of the server beside. */
  const downloadInto = (chosen: FileEntry[], dir: string, target: Place) =>
    queueCopy(tabKey, target.server ? `${labelOf(chosen)}: ${title} \u2192 ${target.server.title}` : `\u2193 ${labelOf(chosen)}`, prefsRef.current.overwrite, chosen, here, target, dir);

  /** Selected rows in the order of the list. */
  const chosen = shown.filter((e) => picked.paths.has(e.path));
  const sel = chosen.length === 1 ? chosen[0] : null;
  const localChosen = (localFolder?.entries ?? []).filter((e) => localPicked.paths.has(e.path));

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

  /** Files and folders: into the folder beside, or where the person says. */
  async function download(list: FileEntry[]) {
    if (list.length === 0) return;
    if (twoPanes) {
      if (localFolder && place) downloadInto(list, localFolder.path, place);
      return;
    }
    const start = prefsRef.current.defaultLocalDir;
    const [first] = list;
    // A link may lead to a folder.
    const folder = first.is_dir || (first.is_symlink && (await api.sftpStat(sessionId, first.path)).is_dir);
    if (list.length === 1 && !folder) {
      const name = localName(first.name, savesOnWindows(start));
      const local = await save({ defaultPath: start ? localJoin(start, name) : name });
      if (local) queueFile({ tab: tabKey, writes: null, dir: "", label: `\u2193 ${first.name}` }, ({ job, session, report, signal }, part) => api.sftpDownload(session(tabKey), first.path, local, { job, part }, report, signal));
      return;
    }
    const dir = await open({ directory: true, multiple: false, title: t("sftp.download_to"), defaultPath: start ?? undefined });
    if (typeof dir === "string") downloadInto(list, dir, COMPUTER);
  }

  /** While folders are compared the other pane goes along into the folder of the same name. */
  function walk(entry: FileEntry | null, go: (path: string) => void, now: string, other: string | null, parent: string | null) {
    if (!comparison) return;
    const partner = entry && comparison.partner.get(entry.path);
    if (partner?.is_dir) go(partner.path);
    else if (!entry && other && parent && baseName(now).toLowerCase() === baseName(other).toLowerCase()) go(parent);
  }
  function goUp() {
    if (!cwd || cwd === "/") return;
    walk(null, (path) => setBesideGo({ path }), cwd, localPath, localFolder?.parent ?? null);
    void load(parentRemote(cwd));
  }

  /** Compare files of the same size by their content. */
  async function compareContent() {
    if (readStop.current) return readStop.current.abort();
    const pairs = comparison?.open ?? [];
    const stop = new AbortController();
    readStop.current = stop;
    setCompareError(null);
    let done = 0;
    setReading({ done, total: pairs.length });
    try {
      for (const pair of pairs) {
        const [left, right] = await Promise.all([api.sftpHash(otherSession, pair.left.path, stop.signal), api.sftpHash(sessionId, pair.right.path, stop.signal)]);
        if (stop.signal.aborted) break;
        setEqual((now) => new Map(now).set(pairKey(pair), left === right));
        setReading({ done: ++done, total: pairs.length });
      }
    } catch (err) {
      if (!stop.signal.aborted) setCompareError(errorText(err));
      // The other file of the pair need not be read any more.
      stop.abort();
    } finally {
      readStop.current = null;
      if (mounted.current) setReading(null);
    }
  }

  /** Mark what one side has and the other lacks or has differently. */
  function selectDifferent(side: "left" | "right") {
    if (!comparison) return;
    const paths = toCopy(comparison[side]);
    const next: Picked = { paths: new Set(paths), focus: paths[0] ?? null, anchor: paths[0] ?? null };
    if (side === "left") setLocalPicked(next);
    else setPicked(next);
  }

  /** Double click or Enter. */
  async function openEntry(entry: FileEntry) {
    try {
      if (entry.is_dir || (entry.is_symlink && (await api.sftpStat(sessionId, entry.path)).is_dir)) {
        walk(entry, (path) => setBesideGo({ path }), "", null, null);
        await load(entry.path);
      }
      // Between servers only a button or a drag copies: a double click is made too easily.
      else if (twoPanes && beside) await edit(entry);
      else await download([entry]);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function edit(entry: FileEntry) {
    if (busy) return;
    setBusy(t("sftp.opening", { name: entry.name }));
    setError(null);
    try {
      const file = await api.sftpReadText(sessionId, entry.path);
      if (mounted.current) onEdit(entry.path, file);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(null);
    }
  }
  useEffect(() => {
    if (savedFile && cwdRef.current && parentRemote(savedFile.path) === cwdRef.current) void load(cwdRef.current, savedFile.path);
  }, [savedFile, load]);

  function rename(entry: FileEntry) {
    if (!cwd) return;
    const name = window.prompt(t("sftp.new_name"), entry.name);
    if (name && name !== entry.name) void act(() => api.sftpRename(sessionId, entry.path, joinRemote(cwd, name)));
  }

  /** Folders are deleted only when they are empty, so one wrong selection cannot take a whole tree along. */
  async function remove(list: FileEntry[]) {
    if (list.length === 0 || busy) return;
    const names = list.slice(0, NAMES_SHOWN).map((e) => (e.is_dir ? `${e.name}/` : e.name));
    if (list.length > NAMES_SHOWN) names.push(t("sftp.and_more", { n: list.length - NAMES_SHOWN }));
    const question = list.length === 1 ? t("sftp.delete_confirm", { name: list[0].name }) : `${t("sftp.delete_many", { n: list.length })}\n\n${names.join("\n")}`;
    const folders = list.some((e) => e.is_dir) ? `\n\n${t("sftp.delete_folders")}` : "";
    if (!(await confirmDelete(question + folders))) return;
    const failures: { name: string; reason: unknown }[] = [];
    try {
      for (const [at, entry] of list.entries()) {
        if (!mounted.current) return;
        if (list.length > 1) setBusy(t("sftp.deleting", { n: at + 1, total: list.length }));
        try {
          await api.sftpRemove(sessionId, entry.path, entry.is_dir);
        } catch (reason) {
          failures.push({ name: entry.name, reason });
        }
      }
    } finally {
      setBusy(null);
    }
    if (cwdRef.current) await load(cwdRef.current);
    const [first] = failures;
    if (!first) return;
    const reason = errorText(first.reason);
    setError(list.length === 1 ? reason : t("sftp.delete_failed", { done: list.length - failures.length, failed: failures.length, name: first.name, reason }));
  }

  /** The menu belongs to the selection; `entry` is the row under the mouse. */
  function rowMenu(entry: FileEntry, list: FileEntry[]): (MenuItem | "separator")[] {
    const many = list.length > 1;
    return [
      ...(many
        ? []
        : entry.is_dir || entry.is_symlink
          ? [{ label: t("sftp.open_folder"), run: () => void openEntry(entry) }]
          : [{ label: t("sftp.edit"), disabled: busy !== null, run: () => void edit(entry) }]),
      ...(!many && entry.is_symlink ? [{ label: t("sftp.edit"), disabled: busy !== null, run: () => void edit(entry) }] : []),
      { label: twoPanes && beside ? t("sftp.copy_to", { name: otherTitle }) : many ? t("sftp.download_many", { n: list.length }) : t("sftp.download"), run: () => void download(list).catch((err) => setError(errorText(err))) },
      copyTo,
      { label: t("sftp.copy_path"), run: () => void navigator.clipboard.writeText(list.map((e) => e.path).join("\n")).catch((err) => setError(errorText(err))) },
      "separator",
      { label: t("access.menu"), run: () => setAccess(list) },
      ...(many ? [] : [{ label: t("sftp.rename"), run: () => rename(entry) }]),
      { label: many ? t("sftp.delete_n", { n: list.length }) : t("common.delete"), danger: true, disabled: busy !== null, run: () => void remove(list) },
    ];
  }

  function onKey(key: ListKey) {
    if (key === "delete") void remove(chosen);
    else if (key === "rename") {
      if (sel) rename(sel);
    } else goUp();
  }

  async function pickUpload(directory: boolean) {
    const answer = await open({ multiple: true, directory, title: t(directory ? "sftp.pick_folders" : "sftp.pick_files"), defaultPath: prefsRef.current.defaultLocalDir ?? undefined });
    const paths = answer === null ? [] : Array.isArray(answer) ? answer : [answer];
    try {
      const files = await Promise.all(
        paths.map(async (path): Promise<FileEntry> => ({ ...(await api.localStat(path)), name: baseName(path), path, is_symlink: false, modified_unix: null, permissions: null })),
      );
      await uploadEntries(files, COMPUTER);
    } catch (err) {
      setError(errorText(err));
    }
  }

  function showPanes(on: boolean) {
    localStorage.setItem(TWO_PANES, on ? "1" : "0");
    setTwoPanes(on);
  }

  function choosePlace(server: Server | null) {
    if (server) lastBeside.set(tabKey, { tabKey: server.tabKey, title: server.title });
    else lastBeside.delete(tabKey);
    setBeside(server && { tabKey: server.tabKey, title: server.title });
    setLocalPicked(NOTHING);
  }

  /** From the pane beside into the open folder. */
  function sendHere(list: FileEntry[]) {
    if (place) void uploadEntries(list, place);
  }

  /** Shows that server beside; the selection stays, so the arrow is all that is left to press. */
  const copyTo: MenuItem = {
    label: t("sftp.copy_to_server"),
    disabled: servers.length === 0,
    hint: servers.length === 0 ? t("sftp.copy_to_none") : undefined,
    run: () => undefined,
    submenu: servers.map((server) => ({
      label: server.title,
      disabled: server.sessionId === null,
      run: () => {
        choosePlace(server);
        showPanes(true);
      },
    })),
  };

  /** Bookmarks of this host and those for every host, and what can be done with the open folder. */
  function bookmarkItems(): (MenuItem | "separator")[] {
    const list = bookmarksFor(prefs.bookmarks, hostId);
    const here = list.filter((mark) => mark.path === cwd);
    const known = (host: string | null) => here.some((mark) => mark.host === host);
    const add = (host: string | null) => onBookmarks(addBookmark(prefs.bookmarks, { host, path: cwd! }));
    return [
      ...list.map((mark) => ({ label: mark.path, hint: mark.host === null ? t("bookmark.all") : undefined, run: () => void load(mark.path) })),
      ...(list.length > 0 ? (["separator"] as const) : []),
      ...(hostId && !known(hostId) ? [{ label: t("bookmark.add"), run: () => add(hostId) }] : []),
      ...(!known(null) ? [{ label: t("bookmark.add_all"), run: () => add(null) }] : []),
      ...here.map((mark) => ({ label: t(mark.host === null ? "bookmark.remove_all" : "bookmark.remove"), run: () => onBookmarks(removeBookmark(prefs.bookmarks, mark)) })),
    ];
  }
  const marked = bookmarksFor(prefs.bookmarks, hostId).some((mark) => mark.path === cwd);

  const uploadItems: MenuItem[] = [
    { label: t("sftp.upload_files"), run: () => void pickUpload(false) },
    { label: t("sftp.upload_folder"), run: () => void pickUpload(true) },
  ];
  const accepts = (data: DataTransfer) => data.types.includes("Files") || (twoPanes && data.types.includes(dragType("local")));
  const sendRight = beside ? t("sftp.copy_to", { name: title }) : t("sftp.send_up");
  const sendLeft = beside ? t("sftp.copy_to", { name: otherTitle }) : t("sftp.send_down");
  const btn = "rounded px-1 py-1 hover:bg-slate-800 disabled:opacity-40";
  const remotePane = (
    <div
      className={`@container relative flex min-h-0 min-w-0 flex-1 flex-col ${dropHover ? "ring-2 ring-inset ring-sky-500" : ""}`}
      onDragOver={(e) => {
        if (!cwd || !accepts(e.dataTransfer)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setDropHover(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropHover(false);
      }}
      onDrop={(e) => {
        if (!accepts(e.dataTransfer)) return;
        e.preventDefault();
        setDropHover(false);
        if (e.dataTransfer.types.includes(dragType("local"))) sendHere(localChosen);
        else uploadDropped(e.dataTransfer.items);
      }}
    >
      <div className="flex flex-wrap items-center gap-x-0.5 gap-y-1 border-b border-slate-800 p-1.5">
        <span className="max-w-40 truncate px-1 font-semibold text-teal-400" title={title}>{twoPanes && beside ? title : "SFTP"}</span>
        <button className={btn} title={t("sftp.up")} disabled={!cwd || cwd === "/"} onClick={goUp}>⬆</button>
        <button className={btn} title={t("sftp.refresh")} disabled={!cwd} onClick={() => cwd && void load(cwd)}>⟳</button>
        <button className={btn} title={t("sftp.to_terminal")} aria-label={t("sftp.to_terminal")} disabled={!cwd} onClick={() => void goToTerminal()}>
          <span className="font-mono text-xs">&gt;_</span>
        </button>
        <button
          className={`${btn} ${marked ? "text-amber-400" : ""}`}
          title={t("bookmark.title")}
          aria-label={t("bookmark.title")}
          aria-haspopup="menu"
          disabled={!cwd}
          onClick={(e) => {
            const at = e.currentTarget.getBoundingClientRect();
            setMenu({ x: at.left, y: at.bottom + 2, items: bookmarkItems() });
          }}
        >
          {marked ? "★" : "☆"}
        </button>
        <button className={btn} title={t("sftp.new_folder")} disabled={!cwd} onClick={newFolder}>+📁</button>
        <button className={btn} title={t("sftp.new_file")} aria-label={t("sftp.new_file")} disabled={!cwd} onClick={askNewFile}>+📄</button>
        <button
          className={btn}
          title={t("sftp.upload")}
          aria-label={t("sftp.upload")}
          aria-haspopup="menu"
          disabled={!cwd}
          onClick={(e) => {
            const at = e.currentTarget.getBoundingClientRect();
            setMenu({ x: at.left, y: at.bottom + 2, items: uploadItems });
          }}
        >
          ⇪
        </button>
        <button className={btn} title={twoPanes ? sendLeft : t("sftp.download")} disabled={chosen.length === 0 || (twoPanes && !localFolder)} onClick={() => void download(chosen).catch((err) => setError(errorText(err)))}>⇩</button>
        <button className={btn} title={t("sftp.rename")} disabled={!sel} onClick={() => sel && rename(sel)}>✎</button>
        <button className={btn} title={t("common.delete")} disabled={chosen.length === 0 || busy !== null} onClick={() => void remove(chosen)}>🗑</button>
        <button className={`${btn} ml-auto ${twoPanes ? "bg-slate-800 text-sky-400" : ""}`} title={t("sftp.two_panes")} aria-label={t("sftp.two_panes")} aria-pressed={twoPanes} onClick={() => showPanes(!twoPanes)}>◫</button>
        <button className={btn} title={t("sftp.close_panel")} onClick={onClose}>×</button>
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
            aria-label={t("sftp.path")}
            spellCheck={false}
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
          />
        </form>
        {error && (
          <div className="flex bg-red-950 px-2 py-1 text-xs text-red-300">
            <span className="mr-auto select-text whitespace-pre-wrap break-words">{error}</span>
            <CopyButton text={error} />
            <button onClick={() => setError(null)}>×</button>
          </div>
        )}
        {busy && <p role="status" className="border-b border-slate-800 px-2 py-1 text-xs text-slate-400">{busy}</p>}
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
      <FileList
        side="remote"
        entries={shown}
        sort={sort}
        onSort={setSort}
        picked={picked}
        onPicked={setPicked}
        loading={loading || !cwd}
        wide={twoPanes}
        onOpen={(entry) => void openEntry(entry)}
        onMenu={(x, y, entry) => {
          if (!cwd) return;
          // The click may just have changed the selection.
          const list = entry && !picked.paths.has(entry.path) ? [entry] : chosen;
          setMenu({
            x,
            y,
            items: entry
              ? rowMenu(entry, list)
              : [
                  { label: t("sftp.menu_new_file"), run: askNewFile },
                  { label: t("sftp.new_folder"), run: newFolder },
                  ...uploadItems,
                  "separator",
                  { label: t("sftp.refresh"), run: () => void load(cwd) },
                ],
          });
        }}
        onKey={onKey}
        marks={marks}
      />
      {dropHover && (
        <div className="pointer-events-none absolute inset-0 z-20 flex items-center justify-center bg-sky-950/60 text-sky-200">
          {t("sftp.drop")}
        </div>
      )}
    </div>
  );
  const chooser = (
    <select
      className="min-w-0 max-w-full truncate rounded bg-slate-950 px-1 py-1 font-semibold text-sky-400 outline-none focus:ring-1 focus:ring-sky-500"
      aria-label={t("sftp.beside")}
      title={servers.length > 0 ? t("sftp.beside") : t("sftp.beside_hint")}
      value={besideKey ?? ""}
      onChange={(e) => choosePlace(servers.find((s) => s.tabKey === e.target.value) ?? null)}
    >
      <option value="">{t("sftp.computer")}</option>
      {beside && !other && <option value={beside.tabKey}>{beside.title}</option>}
      {servers.map((s) => (
        <option key={s.tabKey} value={s.tabKey} disabled={s.sessionId === null && s.tabKey !== besideKey}>{s.title}</option>
      ))}
      {servers.length === 0 && <option disabled>{t("sftp.beside_hint")}</option>}
    </select>
  );
  const active = jobs.filter(unfinished);
  const allHeld = active.length > 0 && active.every((job) => job.held);
  const queueHeader = active.length > 0 && (
    <div className="flex items-center gap-2 pb-1 text-xs text-slate-400">
      <span className="mr-auto">{t("transfer.count", { n: active.length })}</span>
      <label className="flex items-center gap-1">
        {t("transfer.speed")}
        <select className="rounded bg-slate-950 px-1 py-0.5 outline-none focus:ring-1 focus:ring-sky-500" title={t("settings.sftp_speed.hint")} value={prefs.speedLimit} onChange={(e) => onSpeedLimit(Number(e.target.value))}>
          {SPEEDS(prefs.speedLimit).map((kb) => (
            <option key={kb} value={kb}>{speedText(kb)}</option>
          ))}
        </select>
      </label>
      {active.length > 1 && (
        <button type="button" className="rounded px-1 text-slate-500 hover:bg-slate-700 hover:text-slate-200" onClick={() => sftpQueue.hold(active.map((job) => job.id), !allHeld)}>
          {t(allHeld ? "transfer.resume_all" : "transfer.pause_all")}
        </button>
      )}
    </div>
  );
  const arrow = "rounded border border-slate-700 px-1.5 py-2 text-base leading-none hover:bg-slate-800 disabled:opacity-40";
  return (
    <div className={`flex flex-col bg-slate-900 text-sm ${twoPanes ? "absolute inset-0 z-10" : "relative h-full w-[26rem] border-l border-slate-800"}`}>
      <div className="flex min-h-0 flex-1">
        {twoPanes && (
          <>
            {place ? (
              <LocalPane
                key={place.id}
                place={place}
                chooser={chooser}
                startDir={prefs.defaultLocalDir}
                showHidden={prefs.showHidden}
                picked={localPicked}
                onPicked={setLocalPicked}
                onFolder={setLocalFolder}
                changed={localChanged}
                onUpload={beside ? undefined : sendHere}
                onDropRemote={() => void download(chosen)}
                goTo={besideGo}
                onWalk={(entry) => localPath !== null && walk(entry, (path) => void load(path), localPath, cwd, cwd && cwd !== "/" ? parentRemote(cwd) : null)}
                marks={comparison?.left}
                hideSame={onlyDifferent}
                onMenu={(x, y, entry, addFolder, refresh) => {
                  const list = entry && !localPicked.paths.has(entry.path) ? [entry] : localChosen;
                  setMenu({
                    x,
                    y,
                    items: [
                      ...(entry ? [{ label: beside ? t("sftp.copy_to", { name: title }) : list.length > 1 ? t("sftp.upload_many", { n: list.length }) : t("sftp.upload_one"), disabled: !cwd, run: () => sendHere(list) }, "separator" as const] : []),
                      { label: t("sftp.new_folder"), run: addFolder },
                      { label: t("sftp.refresh"), run: refresh },
                    ],
                  });
                }}
              />
            ) : (
              <div className="flex min-w-0 flex-1 flex-col">
                <div className="flex border-b border-slate-800 p-1.5">{chooser}</div>
                <p role="status" className="p-4 text-center text-xs text-slate-400">{t("sftp.beside_offline", { name: otherTitle })}</p>
              </div>
            )}
            <div className="flex shrink-0 flex-col items-center justify-center gap-2 border-x border-slate-800 px-1">
              <button className={arrow} title={sendRight} aria-label={sendRight} disabled={localChosen.length === 0 || !cwd} onClick={() => sendHere(localChosen)}>→</button>
              <button className={arrow} title={sendLeft} aria-label={sendLeft} disabled={chosen.length === 0 || !localFolder} onClick={() => void download(chosen)}>←</button>
              <button className={`${arrow} ${comparing ? "bg-slate-800 text-sky-400" : ""}`} title={t("compare.title")} aria-label={t("compare.title")} aria-pressed={comparing} disabled={!place} onClick={() => setComparing(!comparing)}>≠</button>
            </div>
          </>
        )}
        {remotePane}
      </div>
      {comparison && (
        <CompareBar
          comparison={comparison}
          left={otherTitle || t("sftp.computer")}
          right={title}
          onlyDifferent={onlyDifferent}
          onOnlyDifferent={setOnlyDifferent}
          reading={reading}
          onContent={() => void compareContent()}
          onSelect={selectDifferent}
          error={compareError}
        />
      )}
      <TransferList
        transfers={jobs.map(toTransfer)}
        onDismiss={sftpQueue.dismiss}
        onHold={(id, held) => sftpQueue.hold([id], held)}
        onRetry={sftpQueue.retry}
        header={queueHeader}
      />
      {access && <AccessDialog sessionId={sessionId} entries={access} onClose={() => setAccess(null)} onChanged={() => cwdRef.current && void load(cwdRef.current)} />}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={closeMenu} />}
    </div>
  );
}
