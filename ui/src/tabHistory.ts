/** Visited tabs for the back / forward buttons (`pos` = current entry). */
export interface TabHistory {
  stack: string[];
  pos: number;
}

export const EMPTY_HISTORY: TabHistory = { stack: [], pos: -1 };
const MAX_ENTRIES = 100;

/** Drop closed tabs and record `active` as a visit unless it is already the current entry. */
export function syncHistory(h: TabHistory, open: Set<string>, active: string | null): TabHistory {
  let stack: string[] = [];
  let pos = -1;
  h.stack.forEach((key, i) => {
    if (open.has(key) && stack[stack.length - 1] !== key) stack.push(key);
    if (i <= h.pos) pos = stack.length - 1;
  });
  if (active && open.has(active) && stack[pos] !== active) {
    stack = [...stack.slice(0, pos + 1), active].slice(-MAX_ENTRIES);
    pos = stack.length - 1;
  }
  const same = pos === h.pos && stack.length === h.stack.length && stack.every((k, i) => k === h.stack[i]);
  return same ? h : { stack, pos };
}
