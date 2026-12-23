// Order of the tabs while one is dragged. Plain logic, also run by `npm --prefix ui test`.

interface Keyed {
  key: string;
}

/** Pixels the pointer has to travel before a press on a tab becomes a drag. */
const DRAG_THRESHOLD = 6;

/** Whether a press that moved this far is a drag and no longer a click. */
export function isDrag(dx: number, dy: number): boolean {
  return Math.hypot(dx, dy) >= DRAG_THRESHOLD;
}

/** Gap the pointer is nearest to: 0 is before the first box, `boxes.length` after the last. */
export function dropIndex(boxes: { left: number; right: number }[], x: number): number {
  const at = boxes.findIndex((box) => x < (box.left + box.right) / 2);
  return at < 0 ? boxes.length : at;
}

/**
 * Move tab `key` into gap `index` of its group (`group`: the keys on screen
 * when the gap was chosen). Only the places the group already has are used:
 * tabs of other groups stay where they are, and with them the order of the
 * groups, which follows their first tabs. Returns `items` when nothing changes.
 */
export function moveInGroup<T extends Keyed>(items: T[], group: string[], key: string, index: number): T[] {
  const byKey = new Map(items.map((item) => [item.key, item]));
  const moving = byKey.get(key);
  if (!moving || !group.includes(key)) return items;
  const order = [...group.slice(0, index).filter((k) => k !== key), key, ...group.slice(index).filter((k) => k !== key)];
  // Tabs closed since then have no place any more.
  const members = order.flatMap((k) => byKey.get(k) ?? []);
  const inGroup = new Set(members);
  let next = 0;
  const moved = items.map((item) => (inGroup.has(item) ? members[next++]! : item));
  return moved.every((item, i) => item === items[i]) ? items : moved;
}

/**
 * Order in which the sessions are drawn. It depends on the keys alone, because
 * moving an element in the page would reset scroll positions and reload frames.
 */
export function stableOrder<T extends Keyed>(items: T[]): T[] {
  return [...items].sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
}
