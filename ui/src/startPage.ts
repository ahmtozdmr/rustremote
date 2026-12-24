// What the start page shows. Plain logic, also run by `npm --prefix ui test`.
import type { Tree, TreeNode } from "./api";
import { canCheck } from "./hostCheck.ts";

/** With more folders than this the board shows the top-level folders only. */
export const MAX_FOLDER_ROWS = 12;

export interface BoardRow {
  /** Null: hosts outside of any folder. */
  folder: TreeNode | null;
  hosts: TreeNode[];
}

/**
 * Rows of the status board, in the order of the tree: every folder with hosts of
 * its own, or, when those are too many, every top-level folder with all below it.
 */
export function boardRows(tree: Tree, maxRows = MAX_FOLDER_ROWS): BoardRow[] {
  const byId = new Map(tree.nodes.map((n) => [n.id, n]));
  const loose: TreeNode[] = [];
  const own: BoardRow[] = [];
  const top: BoardRow[] = [];
  const walk = (folder: TreeNode, root: BoardRow) => {
    const row: BoardRow = { folder, hosts: [] };
    own.push(row);
    for (const id of folder.children) {
      const node = byId.get(id);
      if (node?.isFolder) walk(node, root);
      else if (node && canCheck(node)) {
        row.hosts.push(node);
        root.hosts.push(node);
      }
    }
  };
  for (const id of tree.roots) {
    const node = byId.get(id);
    if (node?.isFolder) {
      const root: BoardRow = { folder: node, hosts: [] };
      top.push(root);
      walk(node, root);
    } else if (node && canCheck(node)) loose.push(node);
  }
  const filled = own.filter((row) => row.hosts.length > 0);
  const rows = filled.length > maxRows ? top.filter((row) => row.hosts.length > 0) : filled;
  return loose.length > 0 ? [...rows, { folder: null, hosts: loose }] : rows;
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["day", 86_400_000],
  ["hour", 3_600_000],
  ["minute", 60_000],
];

/** "12 min. ago", "yesterday", … in the language of the UI. */
export function timeAgo(at: number, now: number, lang: string): string {
  const format = new Intl.RelativeTimeFormat(lang, { numeric: "auto", style: "short" });
  // A clock that was set back must not give a time in the future.
  const past = Math.max(0, now - at);
  for (const [unit, ms] of UNITS) if (past >= ms) return format.format(-Math.floor(past / ms), unit);
  return format.format(0, "second");
}
