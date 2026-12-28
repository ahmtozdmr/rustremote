import { useEffect, useMemo, useRef } from "react";
import { formatBytes } from "../api";
import { all, click, move, NOTHING, only, type FileEntry, type Picked, type SortKey } from "../fileList";
import type { Mark } from "../folderCompare";
import { getLang, t } from "../i18n";

export type Side = "remote" | "local" | "left" | "right";
export type ListKey = "delete" | "rename" | "up";
export interface Sort {
  key: SortKey;
  down: boolean;
}

/** Marks rows dragged from one side to the other. */
export const dragType = (side: Side) => `application/x-rustremote-${side}`;

const PAGE = 15;

interface Props {
  side: Side;
  /** Name of the list; else it is that of the server or of this computer. */
  label?: string;
  /** Sorted, hidden files left out. */
  entries: FileEntry[];
  sort: Sort;
  onSort: (sort: Sort) => void;
  picked: Picked;
  onPicked: (picked: Picked) => void;
  loading: boolean;
  /** Room for the date; rows can be dragged to the other side. */
  wide: boolean;
  onOpen: (entry: FileEntry) => void;
  /** `entry` is null for the empty area. */
  onMenu: (x: number, y: number, entry: FileEntry | null) => void;
  onKey: (key: ListKey) => void;
  /** What a comparison with the other side has found, by path. */
  marks?: ReadonlyMap<string, Mark>;
}

const MARKS: Record<Mark, { sign: string; color: string; text: string }> = {
  only: { sign: "+", color: "text-emerald-400", text: "compare.mark_only" },
  different: { sign: "\u2260", color: "text-amber-400", text: "compare.mark_different" },
  date: { sign: "\u2248", color: "text-sky-400", text: "compare.mark_date" },
  same: { sign: "=", color: "text-slate-600", text: "compare.mark_same" },
};

const COLUMNS: [SortKey, string][] = [
  ["name", "sftp.col_name"],
  ["size", "sftp.col_size"],
  ["date", "sftp.col_date"],
];
const WIDTH: Record<SortKey, string> = { name: "min-w-0 flex-1 text-left", size: "w-20 shrink-0 text-right", date: "hidden w-36 shrink-0 text-right @sm:block" };

/**
 * Files of one folder, on the server or on this computer. The pane around it is
 * a `@container`: a narrow one shows no dates.
 */
export default function FileList({ side, label, entries, sort, onSort, picked, onPicked, loading, wide, onOpen, onMenu, onKey, marks }: Props) {
  const order = useMemo(() => entries.map((e) => e.path), [entries]);
  const focusRow = useRef<HTMLDivElement>(null);
  const date = useMemo(() => new Intl.DateTimeFormat(getLang(), { dateStyle: "short", timeStyle: "short" }), []);

  // In braces: newer WebView2 versions return a promise from scrollIntoView, and
  // React would call whatever an effect returns as its cleanup function.
  useEffect(() => {
    focusRow.current?.scrollIntoView({ block: "nearest" });
  }, [picked.focus]);

  const chosen = entries.filter((e) => picked.paths.has(e.path));

  function onKeyDown(e: React.KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey;
    if (e.altKey) return;
    const steps: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: PAGE, PageUp: -PAGE, End: Infinity, Home: -Infinity };
    if (e.key in steps && !ctrl) onPicked(move(order, picked, steps[e.key], e.shiftKey));
    else if (ctrl && !e.shiftKey && e.key.toLowerCase() === "a") onPicked(all(order, picked));
    else if (e.key === " " && !ctrl && picked.focus) onPicked(click(order, picked, picked.focus, { add: true, range: false }));
    else if (e.key === "Enter" && !ctrl && !e.shiftKey) {
      const entry = entries.find((item) => item.path === picked.focus);
      if (entry && !e.repeat) onOpen(entry);
    } else if (e.key === "Delete" && !ctrl) onKey("delete");
    else if (e.key === "F2" && !ctrl) onKey("rename");
    else if (e.key === "Backspace" && !ctrl) onKey("up");
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  return (
    <>
      <div className="flex shrink-0 gap-2 border-b border-slate-800 px-2 text-[11px] text-slate-500">
        {COLUMNS.filter(([key]) => wide || key !== "date").map(([key, label]) => (
          <button
            key={key}
            type="button"
            className={`truncate py-0.5 hover:text-slate-200 ${WIDTH[key]} ${key === "name" ? "pl-6" : ""} ${sort.key === key ? "text-slate-300" : ""}`}
            title={t("sftp.sort_by", { name: t(label) })}
            onClick={() => onSort({ key, down: sort.key === key ? !sort.down : key !== "name" })}
          >
            {t(label)}
            {sort.key === key && (sort.down ? " \u25be" : " \u25b4")}
          </button>
        ))}
      </div>
      <div
        role="listbox"
        aria-multiselectable="true"
        aria-label={label ?? t(side === "remote" ? "sftp.server" : "sftp.computer")}
        tabIndex={0}
        data-files={side}
        className={`group min-h-0 flex-1 overflow-y-auto outline-none ${loading ? "opacity-60" : ""}`}
        onKeyDown={onKeyDown}
        onClick={(e) => e.target === e.currentTarget && onPicked(NOTHING)}
        onContextMenu={(e) => {
          e.preventDefault();
          // Rows open their own menu.
          if (!(e.target as HTMLElement).closest("[data-entry]")) onMenu(e.clientX, e.clientY, null);
        }}
      >
        {entries.map((entry) => {
          const on = picked.paths.has(entry.path);
          const focused = picked.focus === entry.path;
          const found = marks?.get(entry.path);
          const mark = found && MARKS[found];
          return (
            <div
              key={entry.path}
              data-entry
              data-mark={found}
              role="option"
              aria-selected={on}
              ref={focused ? focusRow : undefined}
              draggable={wide}
              onDragStart={(e) => {
                if (!on) onPicked(only(entry.path));
                e.dataTransfer.setData(dragType(side), "1");
                e.dataTransfer.effectAllowed = "copy";
              }}
              onClick={(e) => onPicked(click(order, picked, entry.path, { add: e.ctrlKey || e.metaKey, range: e.shiftKey }))}
              onContextMenu={(e) => {
                e.preventDefault();
                if (!on) onPicked(only(entry.path));
                onMenu(e.clientX, e.clientY, entry);
              }}
              onDoubleClick={() => onOpen(entry)}
              className={`flex cursor-pointer items-center gap-2 px-2 py-0.5 [contain-intrinsic-size:auto_24px] [content-visibility:auto] ${on ? "bg-sky-900/60" : "hover:bg-slate-800"} ${
                focused ? "group-focus:ring-1 group-focus:ring-inset group-focus:ring-sky-600" : ""
              }`}
            >
              <span className="w-4 shrink-0">{entry.is_dir ? "\u{1f4c1}" : entry.is_symlink ? "\u{1f517}" : "\u{1f4c4}"}</span>
              {marks && <span className={`w-3 shrink-0 text-center font-bold ${mark?.color ?? ""}`} title={mark && t(mark.text)}>{mark?.sign}</span>}
              <span className={`min-w-0 flex-1 truncate ${found && found !== "same" ? mark!.color : ""}`} title={wide ? entry.name : undefined}>{entry.name}</span>
              <span className={`${WIDTH.size} text-xs tabular-nums text-slate-500`}>{entry.is_dir ? "" : formatBytes(entry.size)}</span>
              {wide && <span className={`${WIDTH.date} truncate text-xs tabular-nums text-slate-500`}>{entry.modified_unix ? date.format(entry.modified_unix * 1000) : ""}</span>}
            </div>
          );
        })}
        {!loading && entries.length === 0 && <p className="p-3 text-xs text-slate-500">{t("sftp.empty")}</p>}
      </div>
      {chosen.length > 1 && (
        <p role="status" className="shrink-0 border-t border-slate-800 px-2 py-0.5 text-xs tabular-nums text-slate-400">
          {t("sftp.selected", { n: chosen.length })}
          {/* The size of a folder is not known here. */}
          {!chosen.some((e) => e.is_dir) && ` \u00b7 ${formatBytes(chosen.reduce((sum, e) => sum + e.size, 0))}`}
        </p>
      )}
    </>
  );
}
