// Bookmarks of folders on servers. Plain logic, also run by `npm --prefix ui test`.
import type { FolderBookmark } from "./api";

/** As many as the settings take. */
const MAX = 500;

/** Those for a host, its own first; `host` null for a tab without a saved host. */
export function bookmarksFor(all: readonly FolderBookmark[], host: string | null): FolderBookmark[] {
  const list = all.filter((mark) => mark.host === null || mark.host === host);
  return list.sort((a, b) => Number(a.host === null) - Number(b.host === null) || a.path.localeCompare(b.path));
}

const same = (a: FolderBookmark, b: FolderBookmark) => a.host === b.host && a.path === b.path;

export function addBookmark(all: readonly FolderBookmark[], mark: FolderBookmark): FolderBookmark[] {
  return all.some((other) => same(other, mark)) || all.length >= MAX ? [...all] : [...all, mark];
}

export const removeBookmark = (all: readonly FolderBookmark[], mark: FolderBookmark): FolderBookmark[] => all.filter((other) => !same(other, mark));
