// What devices are doing before and after a change, and the inventory. Plain
// logic, also run by `npm --prefix ui test`.
import type { AuditVerdict, ComparedDevice, ConfigKind, DeviceCheck, InventoryDevice, ReadReport, TopicDiff } from "./api";

/** What each kind is sent for a check, shown before it is; Rust has the same lists and uses only its own. */
export const STATE_COMMANDS: Record<ConfigKind, string[]> = {
  huawei: ["display interface brief", "display lldp neighbor brief", "display bgp peer", "display ospf peer brief", "display ip routing-table statistics", "display mac-address total-number"],
  juniper: ["show interfaces terse | no-more", "show lldp neighbors | no-more", "show bgp summary | no-more", "show ospf neighbor | no-more", "show route summary | no-more", "show ethernet-switching table | match entries | no-more"],
  cisco: ["show interface status", "show ip interface brief", "show cdp neighbors detail", "show lldp neighbors detail", "show ip bgp summary", "show ip ospf neighbor", "show ip route summary", "show mac address-table count"],
  fortigate: ["get system interface physical", "get router info bgp summary", "get router info ospf neighbor", "get router info routing-table all"],
  paloalto: ["show interface all", "show routing protocol bgp peer", "show routing protocol ospf neighbor", "show routing route | match total"],
};

/** The same for the inventory. */
export const INVENTORY_COMMANDS: Record<ConfigKind, string[]> = {
  huawei: ["display version", "display esn", "display device manufacture-info", "display patch-information"],
  juniper: ["show version | no-more", "show chassis hardware | no-more", "show system uptime | no-more"],
  cisco: ["show version", "show inventory"],
  fortigate: ["get system status", "get system performance status", "get system ha status"],
  paloalto: ["show system info"],
};

/** A backup older than this is marked: much can have changed since. */
export const OLD_DAYS = 30;
export const isOld = (secs: number, now = Date.now() / 1000): boolean => now - secs > OLD_DAYS * 24 * 3600;

export type ReadGroup = "failed" | "partly" | "read";
export const READ_GROUPS: ReadGroup[] = ["failed", "partly", "read"];
/** What was stored but not understood is worth a look as well. */
export const groupOfRead = (report: ReadReport): ReadGroup =>
  report.state === "partly" || (report.state === "read" && report.understood === 0) ? "partly" : report.state === "read" ? "read" : "failed";

export const auditState = (verdict: AuditVerdict): "ok" | "bad" | "unsure" => (verdict.ok ? "ok" : verdict.unsure ? "unsure" : "bad");

export const differs = (topic: TopicDiff): boolean => topic.changes.length + topic.gone.length + topic.new.length > 0;

export type CheckGroup = "worse" | "changed" | "incomplete" | "same";
export const CHECK_GROUPS: CheckGroup[] = ["worse", "changed", "incomplete", "same"];

/** `same` is only said when every command was answered both times. */
export function groupOfCheck(device: ComparedDevice): CheckGroup {
  if (device.topics.some((topic) => topic.changes.some((change) => change.worse))) return "worse";
  if (device.topics.some(differs)) return "changed";
  return device.topics.some((topic) => topic.compared === "missing") ? "incomplete" : "same";
}

export const readAfter = (check: DeviceCheck): boolean => check.devices.some((device) => device.phase === "after");

/** The newest check that waits for the reading after the change and has one of these hosts. */
export function openCheck(checks: DeviceCheck[], hosts: ReadonlySet<string>): DeviceCheck | null {
  return checks.find((check) => !readAfter(check) && check.devices.some((device) => hosts.has(device.nodeId))) ?? null;
}

/** Order of two versions of one maker: numbers as numbers, `7.2.10` after `7.2.9`. */
export function compareVersions(a: string, b: string): number {
  const parts = (text: string) => text.toLowerCase().match(/\d+|[a-z]+/g) ?? [];
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const [p, q] = [x[i], y[i]];
    if (p === undefined || q === undefined) return p === undefined ? -1 : 1;
    if (p === q) continue;
    const [n, m] = [Number(p), Number(q)];
    if (!Number.isNaN(n) && !Number.isNaN(m)) {
      if (n !== m) return n - m;
      continue;
    }
    return p < q ? -1 : 1;
  }
  return 0;
}

export type InventoryColumn = "name" | "host" | "kind" | "model" | "serial" | "version" | "uptime" | "takenAt";

const natural = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });

/** By a column; what was not read comes last either way. */
export function sortInventory(devices: InventoryDevice[], by: InventoryColumn, down: boolean): InventoryDevice[] {
  const value = (device: InventoryDevice): string | number | null => {
    if (by === "model" || by === "serial") return device.units[0]?.[by] ?? null;
    return device[by];
  };
  return [...devices].sort((a, b) => {
    const [x, y] = [value(a), value(b)];
    if (x === null || y === null) return x === y ? natural(a.name, b.name) : x === null ? 1 : -1;
    const order = typeof x === "number" && typeof y === "number" ? x - y : by === "version" && a.kind === b.kind ? compareVersions(String(x), String(y)) : natural(String(x), String(y));
    return (down ? -order : order) || natural(a.name, b.name);
  });
}

export interface InventoryFilter {
  text: string;
  /** Empty = every maker. */
  kind: ConfigKind | "";
  /** Only versions before this one; versions of two makers cannot be compared, so only with a maker. */
  before: string;
}

export function filterInventory(devices: InventoryDevice[], { text, kind, before }: InventoryFilter): InventoryDevice[] {
  const wanted = text.trim().toLocaleLowerCase();
  return devices.filter((device) => {
    if (kind && device.kind !== kind) return false;
    // A version that could not be read may be an old one.
    if (kind && before.trim() && device.version && compareVersions(device.version, before) >= 0) return false;
    if (!wanted) return true;
    const units = device.units.flatMap((unit) => [unit.model, unit.serial]);
    return [device.name, device.host, device.hostname, device.version, device.patch, ...units].some((value) => value?.toLocaleLowerCase().includes(wanted));
  });
}
