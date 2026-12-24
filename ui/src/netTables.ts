// What switches say about their ports: kinds of devices, what a port is worth
// a look for, and where a computer is plugged in. Plain logic, also run by
// `npm --prefix ui test`.
import type { NetKind, NetNeighbour, NetPort, NetReport, NetScope, Tree, TreeNode } from "./api";
import { groupFits } from "./commands.ts";
import { guessBy } from "./configBackup.ts";

/** In the order they are offered. Makers' names are not translated. */
export const NET_KINDS: { id: NetKind; title: string; words: string[] }[] = [
  { id: "huawei", title: "Huawei", words: ["huawei", "vrp", "cloudengine"] },
  { id: "juniper", title: "Juniper", words: ["juniper", "junos", "srx"] },
  { id: "nexus", title: "Cisco NX-OS", words: ["nexus", "nxos", "n9k", "n7k", "n5k", "n3k"] },
  { id: "cisco", title: "Cisco IOS", words: ["cisco", "catalyst"] },
  { id: "fortigate", title: "FortiGate", words: ["fortigate", "fortinet", "forti", "fgt", "fortios"] },
  { id: "paloalto", title: "Palo Alto", words: ["paloalto", "palo", "panos"] },
  { id: "arista", title: "Arista", words: ["arista", "eos"] },
  { id: "comware", title: "HPE Comware / H3C", words: ["comware", "h3c", "flexfabric", "hpe"] },
  { id: "arubacx", title: "Aruba AOS-CX", words: ["arubacx", "aoscx", "aruba-cx", "aos-cx"] },
  { id: "aruba", title: "ArubaOS-Switch / ProCurve", words: ["aruba", "procurve", "provision"] },
];

const kindIn = (text: string): NetKind | null => NET_KINDS.find((kind) => groupFits(kind.words, text))?.id ?? null;

/** Kind of each host: what was chosen for it before, else by its name, tags and folders. */
export function netKinds(tree: Tree, hosts: TreeNode[], remembered: ReadonlyMap<string, NetKind>): Map<string, NetKind> {
  const kinds = guessBy(tree, hosts, kindIn);
  for (const host of hosts) {
    const kind = remembered.get(host.id);
    if (kind) kinds.set(host.id, kind);
  }
  return kinds;
}

/** What one device said, and when. */
export interface DeviceRead {
  id: string;
  /** Name and address of the connection. */
  name: string;
  host: string;
  kind: NetKind;
  scope: NetScope;
  /** Milliseconds since the epoch. */
  at: number;
  report: NetReport;
}

/** `sw1` of `SW1.example.com`; an address stays whole. */
const shortName = (name: string): string => (/^[\d.]+$/.test(name) ? name : name.split(".")[0]!).trim().toLowerCase();

export const macText = (mac: string): string => (mac.length === 12 ? mac.replace(/(..)(?=.)/g, "$1:") : mac);

// ---- One device: its ports -------------------------------------------------

export type PortFilter = "all" | "free" | "errors" | "plain" | "off" | "neighbours";
export const PORT_FILTERS: PortFilter[] = ["all", "free", "errors", "plain", "off", "neighbours"];

export interface PortRow extends NetPort {
  neighbours: NetNeighbour[];
  /** Different addresses seen on it; null if the MAC table was not read. */
  macs: number | null;
}

/** The ports with what else is known about them. Neighbours of a member show on the member only. */
export function portRows(read: DeviceRead): PortRow[] {
  const tables = read.report.tables;
  if (!tables) return [];
  const macs = new Map<string, Set<string>>();
  for (const row of tables.macs) {
    const set = macs.get(row.port);
    if (set) set.add(row.mac);
    else macs.set(row.port, new Set([row.mac]));
  }
  const readMacs = tables.answers.some((a) => a.part === "macs" && a.state === "read");
  return tables.ports.map((port) => ({
    ...port,
    neighbours: tables.neighbours.filter((n) => n.port === port.name),
    macs: readMacs ? (macs.get(port.name)?.size ?? 0) : null,
  }));
}

/** Discarded and paused frames are no faults of the line. */
const harmless = (name: string): boolean => /discard|pause|carri|drops/i.test(name);
export const portErrors = (port: NetPort): [string, number][] => port.errors.filter(([name]) => !harmless(name));
/** The highest counter: one bad frame counts in several of them, a sum would be too high. */
export const worstError = (port: NetPort): number => Math.max(0, ...portErrors(port).map(([, n]) => n));

export function portFits(port: PortRow, filter: PortFilter): boolean {
  switch (filter) {
    case "all":
      return true;
    case "free":
      // Without a link now; it may belong to a computer that is switched off.
      return !port.logical && port.up === false && port.enabled !== false;
    case "errors":
      return portErrors(port).length > 0;
    case "plain":
      return !port.logical && port.up === true && !port.description;
    case "off":
      return port.enabled === false;
    case "neighbours":
      return port.neighbours.length > 0;
  }
}

/** The host in the tree that a neighbour is: by its address, else by its name. */
export function nodeOf(neighbour: NetNeighbour, nodes: TreeNode[], reads: Iterable<DeviceRead>): TreeNode | null {
  const hosts = nodes.filter((n) => !n.isFolder && n.protocol === "ssh");
  const one = (list: TreeNode[]) => (list.length === 1 ? list[0]! : null);
  const byAddress = neighbour.address ? one(hosts.filter((n) => n.host === neighbour.address)) : null;
  if (byAddress) return byAddress;
  if (!neighbour.device) return null;
  const read = deviceOf(neighbour, [...reads]);
  if (read) return hosts.find((n) => n.id === read.id) ?? null;
  return one(hosts.filter((n) => shortName(n.name) === shortName(neighbour.device)));
}

// ---- Several devices: where is it ------------------------------------------

export type Query = { kind: "ip"; ip: string } | { kind: "mac"; mac: string } | { kind: "part"; part: string };

/** An IPv4 address, a MAC address in any writing, or at least four digits of one. */
export function readQuery(text: string, nodes: TreeNode[] = []): Query | null {
  const wanted = text.trim();
  if (isIp(wanted)) return { kind: "ip", ip: wanted };
  const digits = wanted.replace(/[:.\-\s]/g, "").toLowerCase();
  if (/^[0-9a-f]+$/.test(digits)) {
    if (digits.length === 12) return { kind: "mac", mac: digits };
    // `10.0.20` is on its way to an address.
    if (digits.length >= 4 && digits.length < 12 && !/^\d+(\.\d*)+$/.test(wanted)) return { kind: "part", part: digits };
  }
  // A computer from the list, by its name.
  const named = nodes.filter((n) => !n.isFolder && n.host && isIp(n.host) && n.name.toLowerCase() === wanted.toLowerCase());
  return wanted && named.length === 1 ? { kind: "ip", ip: named[0]!.host! } : null;
}

export const isIp = (text: string): boolean => /^\d{1,3}(\.\d{1,3}){3}$/.test(text) && text.split(".").every((n) => Number(n) < 256);

/** The device that was read and is this neighbour. Two with one name are none. */
function deviceOf(neighbour: NetNeighbour, reads: DeviceRead[], self?: string): DeviceRead | null {
  const others = reads.filter((r) => r.id !== self);
  const one = (list: DeviceRead[]) => (list.length === 1 ? list[0]! : null);
  const byAddress = neighbour.address ? one(others.filter((r) => r.host === neighbour.address)) : null;
  if (byAddress) return byAddress;
  if (!neighbour.device) return null;
  const name = shortName(neighbour.device);
  return one(others.filter((r) => shortName(r.report.device ?? "") === name)) ?? one(others.filter((r) => shortName(r.name) === name));
}

/** The port itself and, of a bundle, its members. */
function linesOf(read: DeviceRead, port: string): string[] {
  const ports = read.report.tables?.ports ?? [];
  return [port, ...ports.filter((p) => p.group === port).map((p) => p.name)];
}

/** `Gi1/0/1` and `GigabitEthernet1/0/1`: the same numbers and the same first letter. */
function alike(a: string, b: string): boolean {
  const parts = (name: string) => /^([a-z]?)[a-z\- ]*?(\d+(?:[/.:]\d+)*)$/.exec(name.trim().toLowerCase());
  const [x, y] = [parts(a), parts(b)];
  return !!x && !!y && x[1] === y[1] && x[2] === y[2];
}

/** Where a link leads to, seen from one side. */
type Links = Map<string, Map<string, DeviceRead>>;

/** Which port leads to which other device that was read. One side is enough: a firewall may say nothing. */
function linksBetween(reads: DeviceRead[]): Links {
  const links: Links = new Map(reads.map((r) => [r.id, new Map()]));
  for (const read of reads) {
    for (const neighbour of read.report.tables?.neighbours ?? []) {
      const other = deviceOf(neighbour, reads, read.id);
      if (!other) continue;
      links.get(read.id)!.set(neighbour.port, other);
      const there = (other.report.tables?.ports ?? []).filter((p) => p.name === neighbour.remotePort || alike(p.name, neighbour.remotePort));
      const back = links.get(other.id)!;
      if (there.length === 1 && !back.has(there[0]!.name)) back.set(there[0]!.name, read);
    }
  }
  return links;
}

/** One line of the answer: the address was seen on this port. */
export interface Sighting {
  read: DeviceRead;
  port: string;
  vlans: string[];
  description: string;
  /** State and speed. */
  status: string;
  /** What the port says is connected. */
  neighbours: NetNeighbour[];
  /** The port leads to another device that was read. */
  link: DeviceRead | null;
  /** The address belongs to the device itself. */
  own: boolean;
  /** Other addresses on the same port. */
  others: number;
}

export interface Place {
  mac: string;
  /** Known addresses of it. */
  ips: string[];
  /** Every device that knows it, the place itself first. */
  sightings: Sighting[];
  /** Where it is plugged in; null if nobody knows the end. */
  best: Sighting | null;
  /**
   * `sure`: the only port that is no link. `behind`: the port leads to a switch
   * that was not read. `likely`: several ports are possible, this has the
   * fewest addresses. `own`: a device that was read. `lost`: the last link leads
   * to a device that does not know the address.
   */
  verdict: "sure" | "behind" | "likely" | "own" | "lost";
  /** From the device farthest away to the place. */
  path: Sighting[];
}

const isSwitch = (n: NetNeighbour) => n.role === "network";

function sightingsOf(mac: string, reads: DeviceRead[], links: Links): Sighting[] {
  const found: Sighting[] = [];
  for (const read of reads) {
    const tables = read.report.tables;
    if (!tables) continue;
    const byPort = new Map<string, { vlans: Set<string>; own: boolean }>();
    for (const row of tables.macs) {
      if (row.mac !== mac) continue;
      const at = byPort.get(row.port) ?? { vlans: new Set<string>(), own: row.own };
      if (row.vlan) at.vlans.add(row.vlan);
      byPort.set(row.port, at);
    }
    for (const [name, { vlans, own }] of byPort) {
      const lines = linesOf(read, name);
      const port = tables.ports.find((p) => p.name === name);
      const all = new Set(tables.macs.filter((row) => row.port === name && !row.own).map((row) => row.mac));
      all.delete(mac);
      const link = own ? null : (lines.map((line) => links.get(read.id)?.get(line)).find((other) => other) ?? null);
      found.push({
        read,
        port: name,
        vlans: [...vlans],
        description: lines.map((line) => tables.ports.find((p) => p.name === line)?.description).find((text) => text) ?? "",
        status: port ? [port.status, port.speed].filter(Boolean).join(", ") : "",
        neighbours: tables.neighbours.filter((n) => lines.includes(n.port)),
        link,
        own,
        others: all.size,
      });
    }
  }
  // Most devices leave their own addresses out of the MAC table; the ARP table marks them.
  for (const read of reads) {
    const row = read.report.tables?.arp.find((one) => one.own && one.mac === mac);
    if (!row || found.some((s) => s.own && s.read === read)) continue;
    const vlan = /^vlan\D*(\d+)$/i.exec(row.port)?.[1];
    found.push({ read, port: row.port, vlans: vlan ? [vlan] : [], description: "", status: "", neighbours: [], link: null, own: true, others: 0 });
  }
  return found;
}

/**
 * Follow the links from each sighting to `end`: the way from the gateway if it
 * is known, else the stretch that all ways share.
 */
function pathTo(end: Sighting, sightings: Sighting[], gateways: ReadonlySet<string>): Sighting[] {
  const ways: Sighting[][] = [];
  for (const start of sightings) {
    const way = [start];
    const seen = new Set([start.read.id]);
    let at = start;
    while (at !== end && at.link && !seen.has(at.link.id)) {
      const target = at.link.id;
      seen.add(target);
      const there = sightings.filter((s) => s.read.id === target);
      const next = there.find((s) => s === end) ?? there.find((s) => s.link) ?? there[0];
      if (!next) break;
      way.push(next);
      at = next;
    }
    if (at === end) ways.push(way);
  }
  ways.sort((a, b) => b.length - a.length);
  const known = ways.find((way) => gateways.has(way[0]!.read.id));
  if (known) return known;
  // Other switches of the same floor have seen the address too; they are not on its way.
  const whole = ways.filter((way) => !ways.some((other) => other.length > way.length && other.includes(way[0]!)));
  let shared = whole[0] ?? [end];
  for (const way of whole) shared = shared.filter((s) => way.includes(s));
  return shared;
}

function placeOf(mac: string, reads: DeviceRead[], links: Links): Place {
  const sightings = sightingsOf(mac, reads, links);
  const ips = [...new Set(reads.flatMap((r) => (r.report.tables?.arp ?? []).filter((row) => row.mac === mac).map((row) => row.ip)))];
  const own = sightings.find((s) => s.own);
  const ends = sightings.filter((s) => !s.own && !s.link);
  // A port with a switch behind it that nobody has read is worth less than one without.
  const hidden = (s: Sighting) => Number(s.neighbours.some(isSwitch));
  ends.sort((a, b) => hidden(a) - hidden(b) || a.others - b.others);
  let best: Sighting | null = null;
  let verdict: Place["verdict"] = "lost";
  if (own) [best, verdict] = [own, "own"];
  else if (ends.length > 0) {
    best = ends[0]!;
    verdict = hidden(best) ? "behind" : ends.length === 1 ? "sure" : "likely";
  }
  // The gateway knows the IP address. A firewall has no MAC table, there the way starts at the switch beside it.
  const gateways = new Set(reads.filter((r) => r.report.tables?.arp.some((row) => row.mac === mac && !row.own)).map((r) => r.id));
  for (const id of [...gateways]) if (!sightings.some((s) => s.read.id === id)) for (const next of links.get(id)?.values() ?? []) gateways.add(next.id);
  const rest = sightings.filter((s) => s !== best).sort((a, b) => Number(!!a.link) - Number(!!b.link) || a.others - b.others);
  return { mac, ips, best, verdict, sightings: best ? [best, ...rest] : rest, path: best ? pathTo(best, sightings, gateways) : [] };
}

export interface Answer {
  places: Place[];
  /** Devices that gave the MAC address of the IP address. */
  arp: { read: DeviceRead; mac: string; port: string; own: boolean }[];
  /** More addresses fit the few digits. */
  more: number;
}

const MAX_PLACES = 20;

/** Look for an address in what the devices said. */
export function findPlaces(query: Query, reads: DeviceRead[]): Answer {
  const links = linksBetween(reads);
  const arp: Answer["arp"] = [];
  let macs: string[];
  if (query.kind === "ip") {
    for (const read of reads) for (const row of read.report.tables?.arp ?? []) if (row.ip === query.ip) arp.push({ read, mac: row.mac, port: row.port, own: row.own });
    macs = [...new Set(arp.map((row) => row.mac))];
  } else if (query.kind === "mac") macs = [query.mac];
  else {
    const all = new Set(reads.flatMap((r) => [...(r.report.tables?.macs ?? []), ...(r.report.tables?.arp ?? [])].map((row) => row.mac)));
    macs = [...all].filter((mac) => mac.includes(query.part)).sort();
  }
  // An address that was typed in and that nobody knows has no place.
  const places = macs.slice(0, MAX_PLACES).map((mac) => placeOf(mac, reads, links)).filter((place) => place.sightings.length > 0 || place.ips.length > 0);
  return { places, arp, more: Math.max(0, macs.length - MAX_PLACES) };
}

/** What a device has not said although it was asked. */
export function gaps(read: DeviceRead): { refused: number; cut: number; unread: number } {
  const answers = read.report.tables?.answers ?? [];
  return {
    refused: answers.filter((a) => a.state === "refused").length,
    cut: answers.filter((a) => a.state === "cut").length,
    unread: answers.reduce((sum, a) => sum + a.unreadTotal, 0),
  };
}
