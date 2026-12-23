// Transfers of several files and folders in one go, in both directions. Plain logic, also run by `npm --prefix ui test`.
import { isSpecial, type FileEntry } from "./fileList.ts";

/** Files sent at the same time: a round trip per small file adds up on slow lines. */
const PARALLEL = 4;
/** That many failures in a row mean the connection or the disk is the problem, not the files. */
const GIVE_UP_AFTER = 8;

export interface Failure {
  /** Path within the transfer. */
  path: string;
  reason: unknown;
}

/** One file; `dir` is its folder within the transfer, "" for the target folder itself. */
export interface Item<S> {
  dir: string;
  /** Name at the target. */
  name: string;
  size: number;
  source: S;
}

export interface Batch<S> {
  /** Every folder to be made, parents first. */
  dirs: string[];
  files: Item<S>[];
  /** What could not be read at the source. */
  unreadable: Failure[];
  /** Links to folders inside the chosen folders: not followed, they may lead in circles. */
  links: number;
}

export interface BatchProgress {
  transferred: number;
  total: number;
  files: { done: number; total: number };
}

export interface BatchResult {
  sent: number;
  /** Already at the target and left as they are. */
  skipped: number;
  links: number;
  /** Files and folders that did not arrive. */
  failed: number;
  first: Failure | null;
  bytes: number;
}

export interface Target<S> {
  /** Path at the target for a path within the transfer; "" is the target folder. */
  at(path: string): string;
  /** True when the folder was created now, false when it was there. */
  ensureDir(path: string): Promise<boolean>;
  /** Names of the files in a folder of the target. */
  fileNames(path: string): Promise<string[]>;
  /** `A` and `a` are the same file. */
  ignoresCase?: boolean;
  /** Asked once, with the paths of all files that are there already. */
  mayOverwrite(paths: string[]): Promise<boolean>;
  send(item: Item<S>, dir: string, onProgress: (bytes: number) => void, signal: AbortSignal): Promise<unknown>;
}

const inside = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);

/** One thing dropped from the file manager. */
export interface Dropped {
  entry: FileSystemEntry | null;
  /** Known at once for files. */
  file: File | null;
}

/** Collect what was dropped, folders with all they contain. */
export async function readDropped(dropped: Dropped[], signal: AbortSignal): Promise<Batch<File>> {
  const batch: Batch<File> = { dirs: [], files: [], unreadable: [], links: 0 };
  const add = (dir: string, file: File) => batch.files.push({ dir, name: file.name, size: file.size, source: file });
  const open: { entry: FileSystemDirectoryEntry; path: string }[] = [];
  for (const { entry, file } of dropped) {
    if (entry?.isDirectory) open.push({ entry: entry as FileSystemDirectoryEntry, path: entry.name });
    else if (file) add("", file);
  }
  for (let next = open.shift(); next; next = open.shift()) {
    const { entry, path } = next;
    batch.dirs.push(path);
    try {
      const reader = entry.createReader();
      for (;;) {
        // Browsers hand out at most 100 entries at a time, and an empty list at the end.
        const part = await new Promise<FileSystemEntry[]>((ok, fail) => reader.readEntries(ok, fail));
        signal.throwIfAborted();
        if (part.length === 0) break;
        for (const item of part) {
          if (item.isDirectory) {
            open.push({ entry: item as FileSystemDirectoryEntry, path: inside(path, item.name) });
            continue;
          }
          try {
            add(path, await new Promise<File>((ok, fail) => (item as FileSystemFileEntry).file(ok, fail)));
          } catch (reason) {
            batch.unreadable.push({ path: inside(path, item.name), reason });
          }
        }
      }
    } catch (reason) {
      signal.throwIfAborted();
      batch.unreadable.push({ path, reason });
    }
  }
  return batch;
}

export interface Source {
  list(path: string): Promise<FileEntry[]>;
  /** What a link leads to. */
  stat(path: string): Promise<{ is_dir: boolean; size: number }>;
  /** Name at the target for `name` in folder `dir` of the transfer. */
  rename?(dir: string, name: string): string;
  /** Reason for a pipe or a device, which cannot be copied. */
  special: Error;
}

/** Collect files and folders by their paths, folders with all they contain. */
export async function readTree(roots: FileEntry[], source: Source, signal: AbortSignal): Promise<Batch<string>> {
  const batch: Batch<string> = { dirs: [], files: [], unreadable: [], links: 0 };
  const open: { from: string; path: string }[] = [];
  const add = async (dir: string, entry: FileEntry, chosen: boolean) => {
    const name = source.rename?.(dir, entry.name) ?? entry.name;
    const path = inside(dir, name);
    if (isSpecial(entry)) {
      batch.unreadable.push({ path, reason: source.special });
      return;
    }
    let { is_dir, size } = entry;
    if (entry.is_symlink) {
      try {
        ({ is_dir, size } = await source.stat(entry.path));
      } catch (reason) {
        signal.throwIfAborted();
        batch.unreadable.push({ path, reason });
        return;
      }
      if (is_dir && !chosen) {
        batch.links++;
        return;
      }
    }
    if (is_dir) open.push({ from: entry.path, path });
    else batch.files.push({ dir, name, size, source: entry.path });
  };
  for (const root of roots) await add("", root, true);
  for (let next = open.shift(); next; next = open.shift()) {
    signal.throwIfAborted();
    batch.dirs.push(next.path);
    try {
      for (const entry of await source.list(next.from)) await add(next.path, entry, false);
    } catch (reason) {
      signal.throwIfAborted();
      batch.unreadable.push({ path: next.path, reason });
    }
  }
  return batch;
}

/**
 * Send a batch; folders of the same name are added to, nothing in them is
 * deleted. A file that fails does not stop the others. Cancelling keeps the
 * files that have arrived completely.
 */
export async function sendBatch<S>(batch: Batch<S>, target: Target<S>, report: (progress: BatchProgress) => void, signal: AbortSignal): Promise<BatchResult> {
  const key = (path: string) => (target.ignoresCase ? path.toLowerCase() : path);
  const failures = [...batch.unreadable];
  const missing = new Set<string>();
  const taken = new Set<string>();
  const look = async (dir: string) => {
    for (const name of await target.fileNames(target.at(dir))) taken.add(key(inside(dir, name)));
  };

  if (batch.files.some((item) => item.dir === "")) await look("");
  for (const dir of batch.dirs) {
    signal.throwIfAborted();
    if (missing.has(dir.slice(0, Math.max(0, dir.lastIndexOf("/"))))) {
      missing.add(dir);
      continue;
    }
    try {
      if (!(await target.ensureDir(target.at(dir)))) await look(dir);
    } catch (reason) {
      // The only folder of the transfer: its reason says it all.
      if (batch.dirs[0] === dir && batch.dirs.every((other) => other === dir || other.startsWith(`${dir}/`)) && batch.files.every((item) => item.dir !== "")) throw reason;
      missing.add(dir);
      failures.push({ path: dir, reason });
    }
  }

  let files = batch.files.filter((item) => !missing.has(item.dir));
  // Folders that could not be made count together with the files they held.
  const failed = failures.length + (batch.files.length - files.length);

  const pathOf = (item: Item<S>) => inside(item.dir, item.name);
  const conflicts = files.map(pathOf).filter((path) => taken.has(key(path)));
  let skipped = 0;
  if (conflicts.length > 0 && !(await target.mayOverwrite(conflicts))) {
    files = files.filter((item) => !taken.has(key(pathOf(item))));
    skipped = conflicts.length;
  }
  signal.throwIfAborted();

  const total = files.reduce((sum, item) => sum + item.size, 0);
  const running = new Map<string, number>();
  let bytes = 0;
  let sent = 0;
  let next = 0;
  let inARow = 0;
  const tell = () => {
    let transferred = bytes;
    for (const part of running.values()) transferred += part;
    report({ transferred, total, files: { done: sent, total: files.length } });
  };
  tell();

  const worker = async () => {
    while (next < files.length && inARow < GIVE_UP_AFTER && !signal.aborted) {
      const item = files[next++];
      const path = pathOf(item);
      try {
        await target.send(item, target.at(item.dir), (part) => {
          running.set(path, part);
          tell();
        }, signal);
        bytes += item.size;
        sent++;
        inARow = 0;
      } catch (reason) {
        if (signal.aborted) return;
        failures.push({ path, reason });
        inARow++;
      } finally {
        running.delete(path);
      }
      tell();
    }
  };
  await Promise.all(Array.from({ length: PARALLEL }, worker));
  signal.throwIfAborted();
  return { sent, skipped, links: batch.links, failed: failed + files.length - sent, first: failures[0] ?? null, bytes };
}
