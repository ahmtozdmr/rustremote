// The daily backup of device configurations: which devices it reads, which of
// them it is time for, and what changed on which day. Plain logic, also run by
// `npm --prefix ui test`.
import type { ConfigKind, ConfigVersion, DailyBackup, DailyTried, Tree, TreeNode } from "./api";
import { canRun } from "./bulkRun.ts";
import type { DeviceHistory } from "./configBackup.ts";

/** Folders and hosts switched on or off; what has no entry goes with the folder above it. */
export type Marks = Readonly<Record<string, boolean>>;
/** The mark of the whole list. */
export const ALL = "";

/** An hour until a device that was not reached is tried again. */
const AGAIN_MS = 3600_000;

const index = (tree: Tree): ReadonlyMap<string, TreeNode> => new Map(tree.nodes.map((n) => [n.id, n]));

/** Whether a folder or host is chosen: what the nearest mark above it says. */
export function isChosen(marks: Marks, nodes: ReadonlyMap<string, TreeNode>, id: string): boolean {
  for (let at: string | null = id; at; at = nodes.get(at)?.parent ?? null) {
    const mark = marks[at];
    if (mark !== undefined) return mark;
  }
  return marks[ALL] ?? false;
}

/** Switch a folder or host on or off, with everything in it. */
export function setChosen(marks: Marks, tree: Tree, id: string, on: boolean): Marks {
  const nodes = index(tree);
  if (id === ALL) return on ? { [ALL]: true } : {};
  const inside = (node: string) => {
    for (let at: string | null = node; at; at = nodes.get(at)?.parent ?? null) if (at === id) return true;
    return false;
  };
  // Marks of folders that are away for now, such as those of a team list, stay.
  const next = Object.fromEntries(Object.entries(marks).filter(([node]) => !inside(node)));
  return isChosen(next, nodes, id) === on ? next : { ...next, [id]: on };
}

export interface DailyDevice {
  id: string;
  kind: ConfigKind;
}

/** The hosts whose configuration can be read. */
const readable = (tree: Tree, kinds: ReadonlyMap<string, ConfigKind>): TreeNode[] => tree.nodes.filter((n) => canRun(n) && kinds.has(n.id));

/** The devices that are chosen. */
export function chosenDevices(tree: Tree, marks: Marks, kinds: ReadonlyMap<string, ConfigKind>): DailyDevice[] {
  const nodes = index(tree);
  return readable(tree, kinds)
    .filter((n) => isChosen(marks, nodes, n.id))
    .map((n) => ({ id: n.id, kind: kinds.get(n.id)! }));
}

export interface ChoiceRow {
  /** `ALL` for the first row. */
  id: string;
  node: TreeNode | null;
  depth: number;
  /** Devices in it that can be read, and how many of them are chosen. */
  count: number;
  chosen: number;
}

/** Folders with devices and the devices themselves, as an indented list. */
export function choiceRows(tree: Tree, marks: Marks, kinds: ReadonlyMap<string, ConfigKind>): ChoiceRow[] {
  const nodes = index(tree);
  const can = new Set(readable(tree, kinds).map((n) => n.id));
  const rows: ChoiceRow[] = [];
  const walk = (ids: string[], depth: number, above: boolean): [number, number] => {
    let count = 0;
    let chosen = 0;
    for (const id of ids) {
      const node = nodes.get(id);
      if (!node) continue;
      const on = marks[id] ?? above;
      if (node.isFolder) {
        const row: ChoiceRow = { id, node, depth, count: 0, chosen: 0 };
        const at = rows.push(row);
        [row.count, row.chosen] = walk(node.children, depth + 1, on);
        if (row.count === 0) rows.length = at - 1;
        count += row.count;
        chosen += row.chosen;
      } else if (can.has(id)) {
        rows.push({ id, node, depth, count: 1, chosen: Number(on) });
        count++;
        chosen += Number(on);
      }
    }
    return [count, chosen];
  };
  const [count, chosen] = walk(tree.roots, 1, marks[ALL] ?? false);
  return [{ id: ALL, node: null, depth: 0, count, chosen }, ...rows];
}

/** The rows on the screen; `closed` folders hide what is in them. */
export function openRows(rows: ChoiceRow[], closed: ReadonlySet<string>): ChoiceRow[] {
  let hidden = Infinity;
  return rows.filter((row) => {
    if (row.depth > hidden) return false;
    hidden = closed.has(row.id) ? row.depth : Infinity;
    return true;
  });
}

/** On the calendar of this computer. */
const sameDay = (secs: number | null | undefined, now: number) => !!secs && new Date(secs * 1000).toDateString() === new Date(now).toDateString();

/**
 * The devices it is time for: those that were not read today. One that was not
 * reached is tried again every hour, any other failure waits for the next day:
 * a wrong password must not be sent all day long.
 * Those that worked the last time come first, because the first device decides
 * whether a login is tried on the others.
 */
export function dueDevices(devices: DailyDevice[], daily: DailyBackup, now: number): DailyDevice[] {
  if (!daily.enabled || sameDay(daily.stoppedAt, now)) return [];
  const due = devices.filter(({ id }) => {
    const tried = daily.tried[id];
    if (!tried) return true;
    if (sameDay(tried.readAt, now)) return false;
    if (!sameDay(tried.failedAt, now)) return true;
    return tried.again && now - tried.failedAt! * 1000 >= AGAIN_MS;
  });
  return inOrder(due, daily);
}

/** The order to read them in. */
export function inOrder(devices: DailyDevice[], daily: DailyBackup): DailyDevice[] {
  const rank = ({ id }: DailyDevice) => {
    const tried = daily.tried[id];
    if (!tried || tried.problem === "held") return 1;
    if (!tried.problem) return 0;
    return tried.problem === "login" ? 3 : 2;
  };
  return [...devices].sort((a, b) => rank(a) - rank(b));
}

export interface DailyChange {
  device: DeviceHistory;
  version: ConfigVersion;
}

/** What changed in the last `days` days, by day, the newest first. */
export function changesByDay(devices: DeviceHistory[], now: number, days: number): { day: Date; changes: DailyChange[] }[] {
  const first = new Date(now);
  first.setHours(0, 0, 0, 0);
  first.setDate(first.getDate() - days + 1);
  const all = devices
    .flatMap((device) => device.versions.filter((v) => v.added !== null && v.takenAt * 1000 >= first.getTime()).map((version) => ({ device, version })))
    .sort((a, b) => b.version.takenAt - a.version.takenAt);
  const out: { day: Date; changes: DailyChange[] }[] = [];
  for (const change of all) {
    const day = new Date(change.version.takenAt * 1000);
    day.setHours(0, 0, 0, 0);
    const last = out[out.length - 1];
    if (last?.day.getTime() === day.getTime()) last.changes.push(change);
    else out.push({ day, changes: [change] });
  }
  return out;
}

/** 0 = today, 1 = yesterday, … by the calendar, also when the clocks change. */
export function daysAgo(day: Date, now: number): number {
  const today = new Date(now);
  return Math.round((Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()) - Date.UTC(day.getFullYear(), day.getMonth(), day.getDate())) / 86_400_000);
}

type Problem = NonNullable<DailyTried["problem"]>;
/** What somebody has to do something about comes first. */
const PROBLEMS: Problem[] = ["login", "held", "key_changed", "key_unknown", "no_config", "other", "cut_off", "unreachable"];

export interface DailyFailure {
  id: string;
  failedAt: number;
  /** When it was read before that. */
  readAt: number | null;
}

export interface DailySummary {
  /** Chosen devices, and how many of them were read today. */
  total: number;
  today: number;
  /** When one was read the last time, in Unix seconds. */
  lastRead: number | null;
  /** Chosen devices that could not be read, by the reason. */
  problems: { problem: Problem; again: boolean; devices: DailyFailure[] }[];
}

export function summary(devices: DailyDevice[], daily: DailyBackup, now: number): DailySummary {
  const tried = devices.flatMap(({ id }) => (daily.tried[id] ? [{ id, ...daily.tried[id] }] : []));
  return {
    total: devices.length,
    today: tried.filter((t) => sameDay(t.readAt, now)).length,
    lastRead: tried.reduce((last, t) => Math.max(last, t.readAt ?? 0), 0) || null,
    problems: PROBLEMS.flatMap((problem) => {
      const failed = tried.filter((t) => t.problem === problem);
      return failed.length > 0 ? [{ problem, again: failed[0]!.again, devices: failed.map(({ id, failedAt, readAt }) => ({ id, failedAt: failedAt ?? 0, readAt })) }] : [];
    }),
  };
}
