import type { DeletedNode } from "./api";

const DAY_MS = 24 * 60 * 60 * 1000;

/** Days until it goes for good, begun ones included. */
export const daysLeft = (entry: DeletedNode, now: number): number => Math.max(0, Math.ceil((entry.endsAt - now) / DAY_MS));

/** Entries with `text` in a name, address or folder, also those of the hosts in a deleted folder. */
export function filterDeleted(list: DeletedNode[], text: string): DeletedNode[] {
  const wanted = text.trim().toLocaleLowerCase("tr");
  if (!wanted) return list;
  const has = (value: string) => value.toLocaleLowerCase("tr").includes(wanted);
  return list.filter((entry) => has(entry.name) || has(entry.host) || has(entry.folders.join(" / ")) || entry.hosts.some(([name, host]) => has(name) || has(host)));
}

/** What to restore so that `entry` is where it was: first the folders that were deleted after it, from the top. */
export function withFolders(list: DeletedNode[], entry: DeletedNode): DeletedNode[] {
  const chain = [entry];
  for (let next = entry.folderEntry; next; next = chain[0]!.folderEntry) {
    const folder = list.find((one) => one.id === next);
    if (!folder || chain.includes(folder)) break;
    chain.unshift(folder);
  }
  return chain;
}
