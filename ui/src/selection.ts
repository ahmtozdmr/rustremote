// Several selected rows in the connection tree. Plain logic, also run by `npm --prefix ui test`.
import type { Tree, TreeNode } from "./api";

const index = (tree: Tree) => new Map(tree.nodes.map((n) => [n.id, n]));

/** The rows on the screen from top to bottom, each with the last row that lies inside it. */
function rows(tree: Tree): { id: string; last: number }[] {
  const byId = index(tree);
  const out: { id: string; last: number }[] = [];
  const walk = (ids: string[]) => {
    for (const id of ids) {
      const node = byId.get(id);
      if (!node) continue;
      const row = { id, last: out.length };
      out.push(row);
      if (node.isFolder && node.expanded) walk(node.children);
      row.last = out.length - 1;
    }
  };
  walk(tree.roots);
  return out;
}

/**
 * Rows from `from` to `to`. A folder means everything in it, so an open folder
 * is taken only when all its rows are in the range: otherwise hosts below the
 * end of the range would be selected with it.
 */
export function rangeOf(tree: Tree, from: string, to: string): string[] {
  const all = rows(tree);
  const a = all.findIndex((row) => row.id === from);
  const b = all.findIndex((row) => row.id === to);
  if (b < 0) return [];
  if (a < 0) return [to];
  const end = Math.max(a, b);
  return all.slice(Math.min(a, b), end + 1).flatMap((row) => (row.last <= end ? [row.id] : []));
}

/** Hosts a selection stands for, in the order of the tree: its own and those in its folders. */
export function hostsOf(tree: Tree, ids: Iterable<string>): TreeNode[] {
  const byId = index(tree);
  const wanted = new Set(ids);
  const out: TreeNode[] = [];
  const walk = (list: string[], inside: boolean) => {
    for (const id of list) {
      const node = byId.get(id);
      if (!node) continue;
      const picked = inside || wanted.has(id);
      if (node.isFolder) walk(node.children, picked);
      else if (picked) out.push(node);
    }
  };
  walk(tree.roots, false);
  return out;
}

/** Whether the node is one of `ids` or lies in one of them. */
export function covers(tree: Tree, ids: ReadonlySet<string>, id: string): boolean {
  const byId = index(tree);
  for (let at: string | null = id; at; at = byId.get(at)?.parent ?? null) if (ids.has(at)) return true;
  return false;
}

/** What is selected in the tree. */
export interface Selection {
  /** The row whose properties are shown; with several rows the one clicked last. */
  id: string | null;
  /** All selected rows when there are several, else empty. */
  picked: ReadonlySet<string>;
  /** Where a range starts. */
  anchor: string | null;
}

export const single = (id: string | null): Selection => ({ id, picked: new Set(), anchor: id });

/** A click with Ctrl (`add`: one row more or less) or Shift (`range`: up to this row; with both, in addition). */
export function pick(tree: Tree, now: Selection, id: string, how: { add: boolean; range: boolean }): Selection {
  const before = now.picked.size > 0 ? now.picked : new Set(now.id ? [now.id] : []);
  const range = how.range && !!now.anchor;
  let next: Set<string>;
  if (range) next = new Set([...(how.add ? before : []), ...rangeOf(tree, now.anchor ?? id, id)]);
  else {
    next = new Set(before);
    if (!next.delete(id)) next.add(id);
  }
  const last = next.has(id) ? id : ([...next].pop() ?? null);
  const anchor = range ? now.anchor : id;
  return next.size > 1 ? { id: last, picked: next, anchor } : { ...single(last), anchor };
}

/** Folders to move something into, as an indented list; those in `skip` are left out with all they contain. */
export function folderChoices(tree: Tree, skip: ReadonlySet<string>): { id: string; label: string }[] {
  const byId = index(tree);
  const out: { id: string; label: string }[] = [];
  const walk = (ids: string[], depth: number) => {
    for (const id of ids) {
      const node = byId.get(id);
      if (!node?.isFolder || skip.has(id)) continue;
      out.push({ id, label: `${"\u00a0\u00a0".repeat(depth)}\u{1f4c1} ${node.name}` });
      walk(node.children, depth + 1);
    }
  };
  walk(tree.roots, 0);
  return out;
}

/** The values and how often each occurs, the most frequent first. */
export function tally(values: string[]): { value: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1);
  return [...counts].map(([value, count]) => ({ value, count })).sort((a, b) => b.count - a.count || a.value.localeCompare(b.value));
}
