// When each host is checked again, and what the hosts of a folder add up to.
// No imports with side effects: also run by `npm --prefix ui test`.
import type { HostStatus, TreeNode } from "./api";
import { onNetwork } from "./serial.ts";

/** Last result of a host, or `"checking"` while a check the user asked for runs. */
export type HostState = Pick<HostStatus, "state" | "latencyMs"> | "checking";

/** First wait after a check without an answer; doubles with every further one. */
const RETRY_MS = 15_000;
/** A result says nothing about a host any more after this time. */
export const STALE_MS = 900_000;

interface CheckRecord {
  /** Address of the last started check. */
  target: string;
  /** End of the last check. */
  at: number;
  /** Checks without an answer since the last answer. */
  fails: number;
  running: boolean;
}
export type CheckRecords = Map<string, CheckRecord>;

/** Hosts with a dot: those with an address on the network that this computer reaches itself. */
export function canCheck(node: TreeNode): boolean {
  return !node.isFolder && !!node.host && onNetwork(node.protocol) && !node.jump;
}

export function checkTarget(node: TreeNode): string {
  return `${node.protocol} ${node.host} ${node.port}`;
}

export function checkStarted(records: CheckRecords, node: TreeNode): void {
  const old = records.get(node.id);
  records.set(node.id, { target: checkTarget(node), at: old?.at ?? 0, fails: old?.fails ?? 0, running: true });
}

/** Note a result, or a better one for the same check; false = it is about an address the host no longer has (`target`), so ignore it. */
export function checkEnded(records: CheckRecords, id: string, online: boolean, now: number, target?: string): boolean {
  const record = records.get(id);
  if (!record || (target !== undefined && record.target !== target)) return false;
  records.set(id, { ...record, at: now, fails: online ? 0 : record.fails + (record.running ? 1 : 0), running: false });
  return true;
}

/** The call ended without a result for these hosts. */
export function checkFailed(records: CheckRecords, ids: string[], now: number): void {
  for (const id of ids) if (records.get(id)?.running) checkEnded(records, id, false, now);
}

/** Forget results nobody has renewed; returns their hosts. */
export function forgetOld(records: CheckRecords, now: number): string[] {
  const old = [...records].filter(([, record]) => !record.running && now - record.at > STALE_MS).map(([id]) => id);
  for (const id of old) records.delete(id);
  return old;
}

/** Which of these hosts to check now. Silent hosts take the longest, so last time's are asked last. */
export function dueHosts(nodes: TreeNode[], records: CheckRecords, intervalMs: number, now: number): TreeNode[] {
  const isDue = (node: TreeNode): boolean => {
    const record = records.get(node.id);
    if (!record || record.target !== checkTarget(node)) return true;
    if (record.running) return false;
    return now - record.at >= (record.fails > 0 ? Math.min(intervalMs, RETRY_MS * 2 ** (record.fails - 1)) : intervalMs);
  };
  const silent = (n: TreeNode) => ((records.get(n.id)?.fails ?? 0) > 0 ? 1 : 0);
  return nodes.filter((n) => canCheck(n) && isDue(n)).sort((a, b) => silent(a) - silent(b));
}

export interface FolderHealth {
  /** Hosts with an address. */
  total: number;
  online: number;
  /** The device is on, its service does not answer. */
  service: number;
  /** No answer, or an unknown name. */
  down: number;
  /** Not asked, because nothing in their network answers. */
  silent: number;
}

/** What a dot's colour says. */
export function reachLevel(state: HostStatus["state"]): "online" | "service" | "down" | "silent" {
  if (state === "online") return "online";
  if (state === "network_silent") return "silent";
  return state === "port_closed" || state === "port_silent" ? "service" : "down";
}

/** Whether there is a result at all: "0 online" would be wrong for hosts nobody has asked yet. */
export const anyChecked = (sum: FolderHealth): boolean => sum.online + sum.service + sum.down > 0;

/** Whether "3 of 50 online" is true: every host was asked. */
export const allChecked = (sum: FolderHealth): boolean => sum.total > 0 && sum.online + sum.service + sum.down === sum.total;

/** Check results of these hosts. */
export function hostSum(hosts: TreeNode[], status: Record<string, HostState>): FolderHealth {
  const sum: FolderHealth = { total: 0, online: 0, service: 0, down: 0, silent: 0 };
  for (const host of hosts) {
    if (!canCheck(host)) continue;
    const state = status[host.id];
    sum.total += 1;
    if (state && state !== "checking") sum[reachLevel(state.state)] += 1;
  }
  return sum;
}

/** Check results of the hosts below every folder, subfolders included. */
export function folderHealth(nodes: TreeNode[], status: Record<string, HostState>): Map<string, FolderHealth> {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const sums = new Map<string, FolderHealth>();
  for (const node of nodes) if (node.isFolder) sums.set(node.id, { total: 0, online: 0, service: 0, down: 0, silent: 0 });
  for (const node of nodes) {
    if (!canCheck(node)) continue;
    const state = status[node.id];
    for (let cur = node.parent; cur; cur = byId.get(cur)?.parent ?? null) {
      const sum = sums.get(cur);
      if (!sum) continue;
      sum.total += 1;
      if (state && state !== "checking") sum[reachLevel(state.state)] += 1;
    }
  }
  return sums;
}
