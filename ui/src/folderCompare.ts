// Compares the folders of the two panes. It only looks: nothing is copied or
// deleted. Plain logic, also run by `npm --prefix ui test`.
import type { FileEntry } from "./fileList.ts";

/**
 * `only`: missing on the other side. `different`: another size, another content or
 * a file on one side and a folder on the other. `date`: same size, another date;
 * transfers do not carry the date over, so the content may well be the same.
 */
export type Mark = "only" | "different" | "date" | "same";

/** Dates this close are the same: some file systems store even seconds only. */
const SAME_DATE_S = 2;

export interface Pair {
  left: FileEntry;
  right: FileEntry;
}

export interface Comparison {
  /** By path. Folders on both sides and links have no mark: what is behind them is not looked at. */
  left: Map<string, Mark>;
  right: Map<string, Mark>;
  /** Same name on both sides, by the path of either. */
  partner: Map<string, FileEntry>;
  /** Files whose content is still to be compared. */
  open: Pair[];
  /** `left` and `right`: only there. */
  counts: { left: number; right: number; different: number; date: number; same: number };
}

interface Names {
  /** Name the entry of the right side, a server, has on the left. */
  nameOf(name: string): string;
  ignoresCase: boolean;
}

/** Stands for one version of two files; a change of either makes the old answer void. */
export const pairKey = ({ left, right }: Pair) => [left, right].map((e) => `${e.path}\n${e.size}\n${e.modified_unix}`).join("\n");

/** `equal`: answers of a comparison of the contents, by `pairKey`. */
export function compareFolders(left: FileEntry[], right: FileEntry[], names: Names, equal: ReadonlyMap<string, boolean>): Comparison {
  const key = (name: string) => (names.ignoresCase ? name.toLowerCase() : name);
  const result: Comparison = { left: new Map(), right: new Map(), partner: new Map(), open: [], counts: { left: 0, right: 0, different: 0, date: 0, same: 0 } };
  const { counts } = result;
  const there = new Map(left.map((entry) => [key(entry.name), entry]));
  for (const entry of right) {
    const name = key(names.nameOf(entry.name));
    const other = there.get(name);
    if (!other) {
      result.right.set(entry.path, "only");
      counts.right++;
      continue;
    }
    there.delete(name);
    result.partner.set(entry.path, other);
    result.partner.set(other.path, entry);
    const mark = compare({ left: other, right: entry }, equal, result.open);
    if (!mark) continue;
    result.left.set(other.path, mark);
    result.right.set(entry.path, mark);
    counts[mark]++;
  }
  for (const entry of there.values()) {
    result.left.set(entry.path, "only");
    counts.left++;
  }
  return result;
}

function compare(pair: Pair, equal: ReadonlyMap<string, boolean>, open: Pair[]): Exclude<Mark, "only"> | null {
  const { left, right } = pair;
  if (left.is_symlink || right.is_symlink) return null;
  if (left.is_dir !== right.is_dir) return "different";
  if (left.is_dir) return null;
  if (left.size !== right.size) return "different";
  const known = equal.get(pairKey(pair));
  if (known !== undefined) return known ? "same" : "different";
  if (left.size === 0) return "same";
  open.push(pair);
  const dates = [left.modified_unix, right.modified_unix];
  return dates[0] !== null && dates[1] !== null && Math.abs(dates[0] - dates[1]) <= SAME_DATE_S ? "same" : "date";
}

/** What one side has and the other lacks or has differently. */
export const toCopy = (marks: ReadonlyMap<string, Mark>): string[] => [...marks].filter(([, mark]) => mark === "only" || mark === "different").map(([path]) => path);
