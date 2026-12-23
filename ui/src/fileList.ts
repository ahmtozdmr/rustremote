// Selection and order of a file list. Plain logic, also run by `npm --prefix ui test`.

/** A file or folder, on the server or on this computer. */
export interface FileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  is_symlink: boolean;
  size: number;
  modified_unix: number | null;
  /** POSIX mode with the file type, if known. */
  permissions: number | null;
}

/** Pipes, sockets and devices: opening one can wait forever. */
export function isSpecial(entry: Pick<FileEntry, "permissions">): boolean {
  const type = (entry.permissions ?? 0) & 0o170000;
  return ![0, 0o100000, 0o040000, 0o120000].includes(type);
}

export interface Picked {
  paths: ReadonlySet<string>;
  /** The row the keyboard is on. */
  focus: string | null;
  /** Where a range starts. */
  anchor: string | null;
}

export const NOTHING: Picked = { paths: new Set(), focus: null, anchor: null };

export const only = (path: string): Picked => ({ paths: new Set([path]), focus: path, anchor: path });

function range(order: string[], from: string | null, to: string): string[] {
  const b = order.indexOf(to);
  const a = from === null ? b : order.indexOf(from);
  return a < 0 ? [to] : order.slice(Math.min(a, b), Math.max(a, b) + 1);
}

/** A click: alone, with Ctrl (`add`), with Shift (`range`) or with both. `order` is what the list shows. */
export function click(order: string[], now: Picked, path: string, how: { add: boolean; range: boolean }): Picked {
  if (how.range) {
    const anchor = now.anchor !== null && order.includes(now.anchor) ? now.anchor : path;
    return { paths: new Set([...(how.add ? now.paths : []), ...range(order, anchor, path)]), focus: path, anchor };
  }
  if (!how.add) return only(path);
  const paths = new Set(now.paths);
  if (!paths.delete(path)) paths.add(path);
  return { paths, focus: path, anchor: path };
}

/** The keyboard moves by `step` rows (±Infinity: to the end); with `extend` the range grows. */
export function move(order: string[], now: Picked, step: number, extend: boolean): Picked {
  if (order.length === 0) return NOTHING;
  const at = now.focus === null ? -1 : order.indexOf(now.focus);
  const to = at < 0 ? (step === Infinity ? order.length - 1 : 0) : Math.max(0, Math.min(order.length - 1, at + step));
  return extend ? click(order, now, order[to], { add: false, range: true }) : only(order[to]);
}

export const all = (order: string[], now: Picked): Picked => ({ ...now, paths: new Set(order) });

/** After a reload: what is not shown any more is not selected any more. */
export function keep(order: string[], now: Picked): Picked {
  const there = new Set(order);
  const kept = (path: string | null) => (path !== null && there.has(path) ? path : null);
  return { paths: new Set([...now.paths].filter((path) => there.has(path))), focus: kept(now.focus), anchor: kept(now.anchor) };
}

export type SortKey = "name" | "size" | "date";

/** Folders first, then by the chosen column; equal ones by name. */
export function sortFiles<T extends FileEntry>(entries: T[], key: SortKey, down: boolean): T[] {
  const byName = (a: T, b: T) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }) || (a.name < b.name ? -1 : 1);
  const value = (e: T) => (key === "size" ? e.size : (e.modified_unix ?? 0));
  const sign = down ? -1 : 1;
  return [...entries].sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
    if (key === "name") return sign * byName(a, b);
    return sign * (value(a) - value(b)) || byName(a, b);
  });
}
