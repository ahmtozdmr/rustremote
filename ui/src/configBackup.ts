// Backups of switch and firewall configurations: which kind a host is, and what
// the stored versions say. Plain logic, also run by `npm --prefix ui test`.
import type { ConfigKind, ConfigVersion, DeviceReport, Tree, TreeNode } from "./api";
import { DEVICE_KINDS, groupFits } from "./commands.ts";

/** What each kind is sent, shown before it is; Rust has the same list and uses only its own. */
export const CONFIG_COMMANDS: Record<ConfigKind, string> = {
  huawei: "display current-configuration",
  juniper: "show configuration | display set | no-more",
  cisco: "show running-config",
  fortigate: "show",
  paloalto: "show config running",
};

export const CONFIG_KINDS = Object.keys(CONFIG_COMMANDS) as ConfigKind[];

/** A maker's name as it is written, not translated. */
export const kindTitle = (kind: ConfigKind): string => DEVICE_KINDS.find((k) => k.id === kind)?.title ?? kind;

const kindIn = (text: string): ConfigKind | null => CONFIG_KINDS.find((kind) => groupFits(DEVICE_KINDS.find((k) => k.id === kind)?.words ?? [], text)) ?? null;

/** Kind of each host by its own name and tags, else by the nearest folder that names one. */
export const guessKinds = (tree: Tree, hosts: TreeNode[]): Map<string, ConfigKind> => guessBy(tree, hosts, kindIn);

export function guessBy<Kind>(tree: Tree, hosts: TreeNode[], kindIn: (text: string) => Kind | null): Map<string, Kind> {
  const byId = new Map(tree.nodes.map((n) => [n.id, n]));
  const found = new Map<string, Kind>();
  for (const host of hosts) {
    let kind = kindIn([host.name, host.host ?? "", ...host.ownTags].join(" "));
    for (let up = byId.get(host.parent ?? ""); up && !kind; up = byId.get(up.parent ?? "")) kind = kindIn([up.name, ...up.ownTags].join(" "));
    if (kind) found.set(host.id, kind);
  }
  return found;
}

export interface DeviceHistory {
  nodeId: string;
  /** Today's name if the host is still in the tree. */
  name: string;
  host: string;
  kind: ConfigKind;
  inTree: boolean;
  /** The newest first, at least one. */
  versions: ConfigVersion[];
  /** When the last change was noticed; null while there is only the first version. */
  changedAt: number | null;
  /** When it was last read. */
  checkedAt: number;
}

/** Versions by device, the last change first, then by name. */
export function histories(versions: ConfigVersion[], nodes: ReadonlyMap<string, TreeNode>): DeviceHistory[] {
  const byNode = new Map<string, ConfigVersion[]>();
  for (const version of versions) {
    const list = byNode.get(version.nodeId);
    if (list) list.push(version);
    else byNode.set(version.nodeId, [version]);
  }
  const all = [...byNode].map(([nodeId, list]): DeviceHistory => {
    const newest = list[0]!;
    const node = nodes.get(nodeId);
    return {
      nodeId,
      name: node?.name ?? newest.name,
      host: node?.host || newest.host,
      kind: newest.kind,
      inTree: !!node,
      versions: list,
      changedAt: list.find((v) => v.added !== null)?.takenAt ?? null,
      checkedAt: Math.max(...list.map((v) => v.checkedAt)),
    };
  });
  return all.sort((a, b) => (b.changedAt ?? 0) - (a.changedAt ?? 0) || a.name.localeCompare(b.name, undefined, { numeric: true }));
}

/** What a version is compared with: the one before it, but half a configuration only if there is nothing else. */
export function baseOf(versions: ConfigVersion[], id: string): ConfigVersion | null {
  const at = versions.findIndex((v) => v.id === id);
  if (at < 0) return null;
  const older = versions.slice(at + 1);
  return (versions[at]!.complete && older.find((v) => v.complete)) || older[0] || null;
}

export type ReportGroup = "changed" | "failed" | "first" | "same";
export const REPORT_GROUPS: ReportGroup[] = ["changed", "failed", "first", "same"];

export const groupOfReport = (report: DeviceReport): ReportGroup =>
  report.state === "changed" || report.state === "first" || report.state === "same" ? report.state : "failed";

/** Name for a file: only characters that Windows takes. */
export function configFileName(name: string, takenAt: number): string {
  const at = new Date(takenAt * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const safe = name.replace(/[<>:"/\\|?*\u0000-\u001f]+/g, "_").replace(/[. ]+$/, "") || "device";
  return `${safe}-${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}-${two(at.getHours())}${two(at.getMinutes())}.txt`;
}
