// Two terminals in view at once. Plain logic, also run by `npm --prefix ui test`.

/** `row`: side by side, `column`: one above the other. */
export type SplitDirection = "row" | "column";

/** Two tabs shown together. A tab is in one split at most. */
export interface Split {
  /** Tab on the left or at the top. */
  first: string;
  second: string;
  direction: SplitDirection;
  /** Share of the first pane, 0 to 1. */
  ratio: number;
}

/** Position inside the tab area, as CSS lengths. */
export interface PaneBox {
  left?: string;
  top?: string;
  right?: string;
  bottom?: string;
}

/** Room between the panes, taken by the bar that resizes them. */
const GAP_PX = 5;
const MIN_RATIO = 0.15;

export function splitOf(splits: Split[], key: string | null): Split | null {
  return splits.find((split) => split.first === key || split.second === key) ?? null;
}

/** The tab shown together with this one. */
export function partnerOf(splits: Split[], key: string | null): string | null {
  const split = splitOf(splits, key);
  return split && (split.first === key ? split.second : split.first);
}

/** Splits without those that have one of these tabs. */
export function withoutTabs(splits: Split[], keys: Iterable<string>): Split[] {
  const gone = new Set(keys);
  const left = splits.filter((split) => !gone.has(split.first) && !gone.has(split.second));
  return left.length === splits.length ? splits : left;
}

/** Show two tabs together; splits they were in before end. */
export function joinTabs(splits: Split[], first: string, second: string, direction: SplitDirection, ratio = 0.5): Split[] {
  if (first === second) return splits;
  return [...withoutTabs(splits, [first, second]), { first, second, direction, ratio }];
}

/** Change the split this tab is in. */
export function changeSplit(splits: Split[], key: string, change: (split: Split) => Split): Split[] {
  const own = splitOf(splits, key);
  return own ? splits.map((split) => (split === own ? change(split) : split)) : splits;
}

export function turned(split: Split): Split {
  return { ...split, direction: split.direction === "row" ? "column" : "row" };
}

/** The terminals change places; each keeps its size. */
export function swapped(split: Split): Split {
  return { ...split, first: split.second, second: split.first, ratio: 1 - split.ratio };
}

/** Share of the first pane when the bar is at `at` pixels of `size`. */
export function ratioAt(at: number, size: number): number {
  if (size <= 0) return 0.5;
  return Math.max(MIN_RATIO, Math.min(1 - MIN_RATIO, at / size));
}

/** Where the bar is. `right`: pixels at the right edge that belong to a side panel. */
function edge(split: Split, right: number): string {
  const size = split.direction === "row" ? `(100% - ${right}px)` : "100%";
  return `${size} * ${split.ratio}`;
}

/** Place of a tab of the split. */
export function paneBox(split: Split, key: string, right: number): PaneBox {
  const at = edge(split, right);
  const box: PaneBox = { left: "0px", top: "0px", right: `${right}px`, bottom: "0px" };
  if (split.first === key) {
    // Lengths from the far side: the pane ends half a gap before the bar's middle.
    if (split.direction === "row") box.right = `calc(100% - ${at} + ${GAP_PX / 2}px)`;
    else box.bottom = `calc(100% - ${at} + ${GAP_PX / 2}px)`;
  } else if (split.direction === "row") box.left = `calc(${at} + ${GAP_PX / 2}px)`;
  else box.top = `calc(${at} + ${GAP_PX / 2}px)`;
  return box;
}

/** Place of the bar between the panes. */
export function barBox(split: Split, right: number): PaneBox & { width?: string; height?: string } {
  const start = `calc(${edge(split, right)} - ${GAP_PX / 2}px)`;
  return split.direction === "row"
    ? { left: start, width: `${GAP_PX}px`, top: "0px", bottom: "0px" }
    : { top: start, height: `${GAP_PX}px`, left: "0px", right: `${right}px` };
}
