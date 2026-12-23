// Upload of a dropped folder with its subfolders. Plain logic, also run by `npm --prefix ui test`.

/** Files sent at the same time: a round trip per small file adds up on slow lines. */
const PARALLEL = 4;
/** That many failures in a row mean the connection or the disk is the problem, not the files. */
const GIVE_UP_AFTER = 8;

export interface Failure {
  /** Path within the upload, starting with the folder's name. */
  path: string;
  reason: unknown;
}

export interface Folder {
  name: string;
  /** Every folder, parents first, starting with the folder itself. */
  dirs: string[];
  files: { dir: string; file: File }[];
  /** What could not be read on this computer. */
  unreadable: Failure[];
}

export interface FolderProgress {
  transferred: number;
  total: number;
  files: { done: number; total: number };
}

export interface FolderResult {
  sent: number;
  /** Already on the server and left as they are. */
  skipped: number;
  /** Files and folders that did not arrive. */
  failed: number;
  first: Failure | null;
  bytes: number;
}

export interface FolderTarget {
  /** True when the folder was created now, false when it was there. */
  ensureDir(path: string): Promise<boolean>;
  /** Names of the files in a remote folder. */
  fileNames(path: string): Promise<string[]>;
  /** Asked once, with the paths of all files that are there already. */
  mayOverwrite(paths: string[]): Promise<boolean>;
  send(file: File, dir: string, onProgress: (bytes: number) => void, signal: AbortSignal): Promise<unknown>;
}

/** Collect the content of a dropped folder. */
export async function readFolder(root: FileSystemDirectoryEntry, signal: AbortSignal): Promise<Folder> {
  const folder: Folder = { name: root.name, dirs: [], files: [], unreadable: [] };
  const open: { entry: FileSystemDirectoryEntry; path: string }[] = [{ entry: root, path: root.name }];
  for (let next = open.shift(); next; next = open.shift()) {
    const { entry, path } = next;
    folder.dirs.push(path);
    try {
      const reader = entry.createReader();
      for (;;) {
        // Browsers hand out at most 100 entries at a time, and an empty list at the end.
        const part = await new Promise<FileSystemEntry[]>((ok, fail) => reader.readEntries(ok, fail));
        signal.throwIfAborted();
        if (part.length === 0) break;
        for (const item of part) {
          const itemPath = `${path}/${item.name}`;
          if (item.isDirectory) {
            open.push({ entry: item as FileSystemDirectoryEntry, path: itemPath });
            continue;
          }
          try {
            const file = await new Promise<File>((ok, fail) => (item as FileSystemFileEntry).file(ok, fail));
            folder.files.push({ dir: path, file });
          } catch (reason) {
            folder.unreadable.push({ path: itemPath, reason });
          }
        }
      }
    } catch (reason) {
      signal.throwIfAborted();
      folder.unreadable.push({ path, reason });
    }
  }
  return folder;
}

/**
 * Send a folder into `remoteDir`; a folder of the same name is added to, nothing
 * in it is deleted. A file that fails does not stop the others. Cancelling keeps
 * the files that have arrived completely.
 */
export async function uploadFolder(
  folder: Folder,
  remoteDir: string,
  target: FolderTarget,
  report: (progress: FolderProgress) => void,
  signal: AbortSignal,
): Promise<FolderResult> {
  const remote = (path: string) => (remoteDir.endsWith("/") ? `${remoteDir}${path}` : `${remoteDir}/${path}`);
  const failures = [...folder.unreadable];
  const missing = new Set<string>();
  const taken = new Set<string>();

  for (const dir of folder.dirs) {
    signal.throwIfAborted();
    const parent = dir.slice(0, Math.max(0, dir.lastIndexOf("/")));
    if (missing.has(parent)) {
      missing.add(dir);
      continue;
    }
    try {
      if (!(await target.ensureDir(remote(dir)))) {
        for (const name of await target.fileNames(remote(dir))) taken.add(`${dir}/${name}`);
      }
    } catch (reason) {
      // Without the folder itself there is nothing to send.
      if (dir === folder.name) throw reason;
      missing.add(dir);
      failures.push({ path: dir, reason });
    }
  }

  let files = folder.files.filter((item) => !missing.has(item.dir));
  // Folders that could not be made count together with the files they held.
  const failed = failures.length + (folder.files.length - files.length);

  const pathOf = (item: { dir: string; file: File }) => `${item.dir}/${item.file.name}`;
  const conflicts = files.map(pathOf).filter((path) => taken.has(path));
  let skipped = 0;
  if (conflicts.length > 0 && !(await target.mayOverwrite(conflicts))) {
    files = files.filter((item) => !taken.has(pathOf(item)));
    skipped = conflicts.length;
  }
  signal.throwIfAborted();

  const total = files.reduce((sum, item) => sum + item.file.size, 0);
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
        await target.send(item.file, remote(item.dir), (part) => {
          running.set(path, part);
          tell();
        }, signal);
        bytes += item.file.size;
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
  return { sent, skipped, failed: failed + files.length - sent, first: failures[0] ?? null, bytes };
}
