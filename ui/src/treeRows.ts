// Rows of the connection tree and which of them are on the screen: with thousands
// of hosts only those are drawn. Plain logic, also run by `npm --prefix ui test`.
import type { Tree, TreeNode } from "./api";

export type QuickSection = "favorites" | "recent" | "smart";

export type TreeRow =
  | { kind: "section"; section: QuickSection; count: number; collapsed: boolean }
  /** A host in a section above the tree; `depth` 1 = in a smart folder. */
  | { kind: "quick"; owner: string; node: TreeNode; depth: number }
  | { kind: "smart"; id: string }
  | { kind: "gap" }
  | { kind: "divider" }
  /** `inside`: a folder above is selected, so this row is changed with it. */
  | { kind: "node"; node: TreeNode; depth: number; inside: boolean };

/** Pixels; the rows are drawn with exactly these heights. */
export const ROW_HEIGHT: Record<TreeRow["kind"], number> = { section: 20, quick: 24, smart: 28, gap: 4, divider: 5, node: 28 };
/** A host of the tree with its address on a second line. */
export const TALL_HOST_HEIGHT = 36;

export const rowHeight = (row: TreeRow, tallHosts: boolean): number =>
  tallHosts && row.kind === "node" && !row.node.isFolder ? TALL_HOST_HEIGHT : ROW_HEIGHT[row.kind];

export function rowKey(row: TreeRow, index: number): string {
  switch (row.kind) {
    case "section":
      return `section-${row.section}`;
    case "quick":
      return `${row.owner}-${row.node.id}`;
    case "smart":
      return `smart-${row.id}`;
    case "node":
      return row.node.id;
    default:
      return `${row.kind}-${index}`;
  }
}

/** The rows of all folders that are open. */
export function nodeRows(tree: Tree, picked: ReadonlySet<string>): TreeRow[] {
  const byId = new Map(tree.nodes.map((n) => [n.id, n]));
  const out: TreeRow[] = [];
  let lined = false;
  const walk = (ids: string[], depth: number, inside: boolean) => {
    for (const id of ids) {
      const node = byId.get(id);
      if (!node) continue;
      // The lists of the team follow the personal tree.
      if (depth === 0 && node.team && !lined) {
        if (out.length > 0) out.push({ kind: "divider" });
        lined = true;
      }
      out.push({ kind: "node", node, depth, inside });
      if (node.isFolder && node.expanded) walk(node.children, depth + 1, inside || picked.has(id));
    }
  };
  walk(tree.roots, 0, false);
  return out;
}

/** Upper edge of every row, and the height of all rows as the last entry. */
export function rowOffsets(rows: TreeRow[], tallHosts = false): number[] {
  const out = [0];
  for (const row of rows) out.push(out[out.length - 1]! + rowHeight(row, tallHosts));
  return out;
}

/** Rows from `first` up to, but not including, `end` that touch the area from `top` to `bottom`. */
export function rowsBetween(offsets: number[], top: number, bottom: number): { first: number; end: number } {
  const count = offsets.length - 1;
  /** First row for which `after` is true. */
  const search = (after: (row: number) => boolean) => {
    let low = 0;
    let high = count;
    while (low < high) {
      const mid = (low + high) >> 1;
      if (after(mid)) high = mid;
      else low = mid + 1;
    }
    return low;
  };
  const first = search((row) => offsets[row + 1]! > top);
  return { first, end: Math.max(first, search((row) => offsets[row]! >= bottom)) };
}

/** Scroll position that shows the row from `top` to `bottom`: unchanged when all of it is on the screen already, else the row is in the middle. */
export const scrollToShow = (top: number, bottom: number, scrolled: number, height: number): number =>
  top >= scrolled && bottom <= scrolled + height ? scrolled : Math.max(0, (top + bottom - height) / 2);
