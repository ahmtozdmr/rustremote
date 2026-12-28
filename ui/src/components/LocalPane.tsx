import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type LocalFolder } from "../api";
import { keep, NOTHING, sortFiles, type FileEntry, type Picked } from "../fileList";
import { COMPUTER, type Place } from "../filePlace";
import type { Mark } from "../folderCompare";
import { t } from "../i18n";
import CopyButton from "./CopyButton";
import FileList, { dragType, type Side, type Sort } from "./FileList";

/** The folder shown last at each place, for the next panel of this run. */
const lastFolders = new Map<string, string>();

interface Props {
  /** Fixed while the pane is mounted. */
  place: Place;
  /** Which of two panes it is; by default the one beside the server of a tab. */
  side?: "local" | "left" | "right";
  /** Name of the file list. */
  label?: string;
  /** Chooses the place; stands where the title was. */
  chooser: React.ReactNode;
  startDir: string | null;
  showHidden: boolean;
  picked: Picked;
  onPicked: (picked: Picked) => void;
  /** What the pane shows now; null while there is nothing. */
  onFolder: (folder: LocalFolder | null) => void;
  /** Counts up when files have arrived here. */
  changed: number;
  /** Double click on a file. */
  onUpload?: (entries: FileEntry[]) => void;
  onMenu: (x: number, y: number, entry: FileEntry | null, newFolder: () => void, refresh: () => void) => void;
  /** Rows of the other pane were dropped here. */
  onDropRemote: () => void;
  /** Shows this folder; a new object each time. */
  goTo?: { path: string } | null;
  /** The person opened a folder here, or with null went one up. */
  onWalk?: (entry: FileEntry | null) => void;
  marks?: ReadonlyMap<string, Mark>;
  /** Leaves out what is the same on the other side. */
  hideSame?: boolean;
}

const BESIDE: Record<"local" | "left" | "right", Side> = { local: "remote", left: "right", right: "left" };

/** This computer or a second server, beside the server of the tab. Shows folders and creates them; it never changes or deletes files. */
export default function LocalPane({ place, side = "local", label, chooser, startDir, showHidden, picked, onPicked, onFolder, changed, onUpload, onMenu, onDropRemote, goTo, onWalk, marks, hideSame }: Props) {
  const [folder, setFolder] = useState<LocalFolder | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [drives, setDrives] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [sort, setSort] = useState<Sort>({ key: "name", down: false });
  const [hover, setHover] = useState(false);

  const shown = useMemo(
    () => sortFiles((folder?.entries ?? []).filter((e) => (showHidden || !e.name.startsWith(".")) && !(hideSame && marks?.get(e.path) === "same")), sort.key, sort.down),
    [folder, showHidden, sort, hideSame, marks],
  );
  const now = useRef({ folder, picked, onPicked, onFolder, shown });
  now.current = { folder, picked, onPicked, onFolder, shown };
  /** Only the answer to the newest request counts. */
  const request = useRef(0);

  const load = useCallback(async (path: string): Promise<boolean> => {
    const id = ++request.current;
    setLoading(true);
    try {
      const next = await place.list(path);
      if (id !== request.current) return true;
      const same = next.path === now.current.folder?.path;
      lastFolders.set(place.id, next.path);
      setFolder(next);
      setPathInput(next.path);
      setError(null);
      now.current.onFolder(next);
      now.current.onPicked(same ? keep(next.entries.map((e) => e.path), now.current.picked) : NOTHING);
      return true;
    } catch (err) {
      if (id === request.current) setError(errorText(err));
      return false;
    } finally {
      if (id === request.current) setLoading(false);
    }
  }, [place]);

  useEffect(() => {
    let live = true;
    if (place === COMPUTER) void api.localDrives().then((list) => live && setDrives(list)).catch(() => undefined);
    void (async () => {
      // Also opens the SFTP channel of a server.
      const home = await place.start();
      for (const dir of [lastFolders.get(place.id), place === COMPUTER ? startDir : null]) if (dir && live && (await load(dir))) return;
      if (live) await load(home);
    })().catch((err) => live && setError(errorText(err)));
    return () => {
      live = false;
      request.current++;
      now.current.onFolder(null);
    };
    // Only once: later the person decides which folder is shown.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [load]);

  const refresh = useCallback(() => {
    if (now.current.folder) void load(now.current.folder.path);
  }, [load]);
  useEffect(() => {
    if (changed > 0) refresh();
  }, [changed, refresh]);

  useEffect(() => {
    if (goTo) void load(goTo.path);
  }, [goTo, load]);

  function up() {
    if (!folder?.parent) return;
    onWalk?.(null);
    void load(folder.parent);
  }

  async function newFolder() {
    const name = folder && window.prompt(t("sftp.folder_name"));
    if (!folder || !name) return;
    try {
      const created = await place.ensureDir(place.join(folder.path, name));
      await load(folder.path);
      if (!created) setError(t("error.sftp_exists"));
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function open(entry: FileEntry) {
    try {
      if (entry.is_dir || (entry.is_symlink && (await place.stat(entry.path)).is_dir)) {
        onWalk?.(entry);
        await load(entry.path);
      }
      else onUpload?.([entry]);
    } catch (err) {
      setError(errorText(err));
    }
  }

  const drive = drives.find((d) => folder?.path.toLowerCase().startsWith(d.toLowerCase())) ?? "";
  const btn = "rounded px-2 py-1 hover:bg-slate-800 disabled:opacity-40";
  return (
    <div
      className={`@container relative flex min-w-0 flex-1 flex-col ${hover ? "ring-2 ring-inset ring-sky-500" : ""}`}
      onDragOver={(e) => {
        if (!folder || !e.dataTransfer.types.includes(dragType(BESIDE[side]))) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setHover(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHover(false);
      }}
      onDrop={(e) => {
        if (!e.dataTransfer.types.includes(dragType(BESIDE[side]))) return;
        e.preventDefault();
        setHover(false);
        onDropRemote();
      }}
    >
      <div className="flex flex-wrap items-center gap-1 border-b border-slate-800 p-1.5">
        {chooser}
        {drives.length > 0 && (
          <select className="rounded bg-slate-950 px-1 py-1 text-xs outline-none focus:ring-1 focus:ring-sky-500" aria-label={t("sftp.drive")} title={t("sftp.drive")} value={drive} onChange={(e) => void load(e.target.value)}>
            {!drive && <option value="" />}
            {drives.map((d) => (
              <option key={d} value={d}>{d}</option>
            ))}
          </select>
        )}
        <button className={btn} title={t("sftp.up")} aria-label={t("sftp.up")} disabled={!folder?.parent} onClick={up}>⬆</button>
        <button className={btn} title={t("sftp.refresh")} aria-label={t("sftp.refresh")} disabled={!folder} onClick={refresh}>⟳</button>
        <button className={btn} title={t("sftp.new_folder")} aria-label={t("sftp.new_folder")} disabled={!folder || place.fixed?.(folder.path)} onClick={() => void newFolder()}>+📁</button>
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
        <div role="alert" className="flex bg-red-950 px-2 py-1 text-xs text-red-300">
          <span className="mr-auto select-text">{error}</span>
          <CopyButton text={error} />
          <button title={t("common.close")} aria-label={t("common.close")} onClick={() => setError(null)}>×</button>
        </div>
      )}
      <FileList
        side={side}
        label={label}
        entries={shown}
        sort={sort}
        onSort={setSort}
        picked={picked}
        onPicked={onPicked}
        loading={loading || !folder}
        wide
        onOpen={(entry) => void open(entry)}
        onMenu={(x, y, entry) => onMenu(x, y, entry, () => void newFolder(), refresh)}
        onKey={(key) => key === "up" && up()}
        marks={marks}
      />
    </div>
  );
}
