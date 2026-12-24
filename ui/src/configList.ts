// The list of devices whose configuration is backed up: what is in it, what came
// of each the last time, which of them the daily run reads now, and what changed
// on which day. Plain logic, also run by `npm --prefix ui test`.
import type { ConfigKind, ConfigVersion, DailyBackup, DailyTried, DeviceReport, Tree, TreeNode } from "./api";
import { canRun } from "./bulkRun.ts";
import { groupOfReport, type DeviceHistory, type ReportGroup } from "./configBackup.ts";
import { deviceKinds } from "./deviceKind.ts";
import { hostsOf } from "./selection.ts";

/** Folders and hosts switched on or off; what has no entry goes with the folder above it. */
export type Marks = Readonly<Record<string, boolean>>;
/** The mark of the whole tree. */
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

/** Put a folder with everything in it, or one host, into the list. */
export const addToList = (marks: Marks, tree: Tree, id: string): Marks =>
  // A host that was asked for by name is listed even if its kind is not known.
  id !== ALL && !index(tree).get(id)?.isFolder ? { ...marks, [id]: true } : setChosen(marks, tree, id, true);

/** Whether adding it would change nothing. */
export function inList(marks: Marks, tree: Tree, node: TreeNode): boolean {
  if (!node.isFolder) return marks[node.id] === true;
  const nodes = index(tree);
  return isChosen(marks, nodes, node.id) && hostsOf(tree, [node.id]).every((host) => isChosen(marks, nodes, host.id));
}

export interface Listed {
  /** In the order of the tree. */
  devices: TreeNode[];
  /** Hosts in the chosen folders that may be switches; servers are left out. */
  unknown: TreeNode[];
}

/** What is in the list. */
export function listed(tree: Tree, marks: Marks, kinds: ReadonlyMap<string, ConfigKind>): Listed {
  const nodes = index(tree);
  const found = deviceKinds(tree);
  const all: Listed = { devices: [], unknown: [] };
  for (const host of hostsOf(tree, tree.roots)) {
    if (!canRun(host) || !isChosen(marks, nodes, host.id)) continue;
    if (kinds.has(host.id) || marks[host.id]) all.devices.push(host);
    else if (!found.has(host.id)) all.unknown.push(host);
  }
  return all;
}

export interface ListDevice {
  id: string;
  kind: ConfigKind;
}

/** The devices in the list that can be read. */
export const readable = (devices: TreeNode[], kinds: ReadonlyMap<string, ConfigKind>): ListDevice[] =>
  devices.flatMap(({ id }) => {
    const kind = kinds.get(id);
    return kind ? [{ id, kind }] : [];
  });

export interface FolderHosts {
  /** Null for hosts outside of all folders. */
  folder: TreeNode | null;
  /** Names from the top down to the folder. */
  path: string;
  hosts: TreeNode[];
}

/** Hosts by the folder they are in. */
export function byFolder(tree: Tree, hosts: TreeNode[]): FolderHosts[] {
  const nodes = index(tree);
  const groups = new Map<string | null, FolderHosts>();
  for (const host of hosts) {
    const group = groups.get(host.parent);
    if (group) {
      group.hosts.push(host);
      continue;
    }
    const names: string[] = [];
    for (let at = nodes.get(host.parent ?? ""); at; at = nodes.get(at.parent ?? "")) names.unshift(at.name);
    groups.set(host.parent, { folder: nodes.get(host.parent ?? "") ?? null, path: names.join(" \u203a "), hosts: [host] });
  }
  return [...groups.values()];
}

export type Problem = NonNullable<DailyTried["problem"]>;
/** What somebody has to do something about comes first. */
export const PROBLEMS: Problem[] = ["login", "held", "key_changed", "key_unknown", "no_config", "other", "cut_off", "unreachable"];

/** What came of a device the last time. */
export interface LastResult {
  group: ReportGroup;
  /** In Unix seconds; null while the run that has read it goes on. */
  at: number | null;
  /** The configuration to show. */
  version: string | null;
  added: number;
  removed: number;
  problem: Problem | null;
}

/** From what is stored, or from the run that has just read it. */
export function lastResult(device: DeviceHistory | undefined, tried: DailyTried | undefined, report: DeviceReport | null): LastResult | null {
  const newest = device?.versions[0];
  // Not its turn before the run was stopped: that says nothing new.
  if (report && report.state !== "skipped" && report.state !== "stopped") {
    const group = groupOfReport(report);
    if (group === "failed") return { group, at: tried?.failedAt ?? null, version: newest?.id ?? null, added: 0, removed: 0, problem: report.problem ?? "other" };
    return { group, at: device && newest?.id === report.version ? device.checkedAt : null, version: report.version, added: report.added, removed: report.removed, problem: null };
  }
  // A reading that worked takes the problem away.
  if (tried?.problem) return { group: "failed", at: tried.failedAt, version: newest?.id ?? null, added: 0, removed: 0, problem: tried.problem };
  if (!device || !newest) return null;
  const group = newest.takenAt < device.checkedAt ? "same" : newest.added === null ? "first" : "changed";
  return { group, at: device.checkedAt, version: newest.id, added: newest.added ?? 0, removed: newest.removed ?? 0, problem: null };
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
export function dueDevices(devices: ListDevice[], daily: DailyBackup, now: number): ListDevice[] {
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
export function inOrder(devices: ListDevice[], daily: DailyBackup): ListDevice[] {
  const rank = ({ id }: ListDevice) => {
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

/** How many devices of the list were read today. */
export const readToday = (devices: ListDevice[], daily: DailyBackup, now: number): number => devices.filter(({ id }) => sameDay(daily.tried[id]?.readAt, now)).length;
