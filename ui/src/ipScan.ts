// IP scan: what the window makes of the hosts that answer. Plain logic, also run by
// `npm --prefix ui test`.
import type { ScanHost, ScanNews, TreeNode } from "./api";
import { bareHost } from "./address.ts";
import { PORT_TARGETS, type PortTarget } from "./importPorts.ts";
import { parseIpv4 } from "./ipCalc.ts";

/** Connections RustRemote has, and the pages of Proxmox VE and Nutanix. */
export const SCAN_PORTS = "22, 80, 443, 3389, 5900, 8006, 9440";

/** Usual ports; also the port of the choices of a host without an open one. */
const DEFAULT_PORT: Record<PortTarget, number> = { ssh: 22, rdp: 3389, vnc: 5900, http: 80, https: 443 };
/** A Windows server may have SSH too, and most servers have some web page. */
const ORDER: PortTarget[] = ["rdp", "ssh", "vnc", "https", "http"];

export interface ScanRow {
  address: string;
  /** From the name server, with its domain. */
  dns: string | null;
  open: ScanHost["open"];
}

/** Rows by address with one more piece of news. */
export function withNews(rows: ReadonlyMap<string, ScanRow>, news: Exclude<ScanNews, { kind: "progress" }>): Map<string, ScanRow> {
  const old = rows.get(news.address) ?? { address: news.address, dns: null, open: [] };
  return new Map(rows).set(news.address, news.kind === "name" ? { ...old, dns: news.name } : { ...old, open: news.open });
}

/** In the order of the addresses. */
export const sortedRows = (rows: ReadonlyMap<string, ScanRow>): ScanRow[] => [...rows.values()].sort((a, b) => Number((parseIpv4(a.address) ?? 0n) - (parseIpv4(b.address) ?? 0n)));

/** How a host can be added: a protocol and its port. */
export interface ScanChoice {
  key: string;
  target: PortTarget;
  port: number;
  label: string;
}

function choice(target: PortTarget, port: number): ScanChoice {
  const label = PORT_TARGETS.find((x) => x.id === target)!.label;
  return { key: `${target}:${port}`, target, port, label: port === DEFAULT_PORT[target] ? label : `${label} :${port}` };
}

/**
 * The likely one first. A known port has one meaning, any other open port can be everything;
 * without an open port the usual ones are offered.
 */
export function choicesOf(row: ScanRow): ScanChoice[] {
  if (row.open.length === 0) return PORT_TARGETS.map(({ id }) => choice(id, DEFAULT_PORT[id]));
  const known = row.open.flatMap(({ port, target }) => (target ? [choice(target, port)] : []));
  known.sort((a, b) => ORDER.indexOf(a.target) - ORDER.indexOf(b.target) || a.port - b.port);
  return [...known, ...row.open.filter((x) => !x.target).flatMap(({ port }) => PORT_TARGETS.map(({ id }) => choice(id, port)))];
}

/** Short name of the name server, else the address. */
export const suggestedName = (row: ScanRow): string => row.dns?.split(".")[0] || row.address;

/** Finds the host of the list with the address or the full name of a row. */
export function listedHosts(nodes: TreeNode[]): (row: ScanRow) => TreeNode | null {
  const byHost = new Map<string, TreeNode>();
  for (const node of nodes) {
    if (node.isFolder || !node.host) continue;
    const host = bareHost(node.host).toLowerCase();
    if (host && !byHost.has(host)) byHost.set(host, node);
  }
  return (row) => byHost.get(row.address) ?? (row.dns ? byHost.get(row.dns.toLowerCase()) : undefined) ?? null;
}

/** `10.1.2.x` for an IPv4 address: the subnet a scan starts with. */
export function subnetOf(host: string | null | undefined): string {
  const bare = bareHost(host ?? "");
  return parseIpv4(bare) === null ? "" : bare.replace(/\d+$/, "x");
}

/** Text of a subnet or range where one host was expected; a host name never looks like this. */
export const looksLikeSubnet = (text: string): boolean => /^\d+(\.(\d+|x|\*)){1,3}$/i.test(text.trim()) ? parseIpv4(text.trim()) === null : /^\d+\.\d+\.\d+\.\d+\s*[/-]\s*\d[\d.]*$/.test(text.trim());
