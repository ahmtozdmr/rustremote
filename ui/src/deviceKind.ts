// What kind of device a host is. It decides which tools and commands are
// offered. Set on a host or a folder, else what the SSH server called itself or
// what the names say. Plain logic, also run by `npm --prefix ui test`.
import type { ConfigKind, NetKind, Tree } from "./api";
import { DEVICE_KINDS, groupFits, isOtherProduct, type DeviceKind } from "./commands.ts";

/** Set by hand: none of the kinds in the list. */
export const OTHER_KIND = "other";

export interface FoundKind {
  /** Id in `DEVICE_KINDS`, `other`, or one that only a later version knows. */
  id: string;
  /** `set` by the user, `seen` at a connection, only guessed from a `name`. */
  from: "set" | "seen" | "name";
}

const byId = new Map(DEVICE_KINDS.map((k) => [k.id, k]));

export const kindInfo = (id: string | null | undefined): DeviceKind | undefined => byId.get(id ?? "");

// A word of one kind says more than a word that several share.
const uses = new Map<string, number>();
for (const word of DEVICE_KINDS.flatMap((k) => k.words)) uses.set(word, (uses.get(word) ?? 0) + 1);
// "nexus" is among the words of Cisco only for its ready-made commands.
const own = (kind: DeviceKind) => (kind.id === "nexus" ? kind.words : kind.words.filter((w) => uses.get(w) === 1));
/** Series before makers: "cisco-asa1" is an ASA. */
const SERIES = ["nexus", "asa", "arubacx", "arubawlan"];
const ORDER = [...SERIES.map((id) => byId.get(id)!), ...DEVICE_KINDS.filter((k) => !SERIES.includes(k.id))].map((kind) => ({ id: kind.id, words: own(kind) }));

const known = new Map<string, string | null>();

/** The kind a text names. */
export function nameKind(text: string): string | null {
  const before = known.get(text);
  if (before !== undefined) return before;
  const kind = ORDER.find((k) => groupFits(k.words, text))?.id ?? (groupFits(["aruba"], text) ? "procurve" : null) ?? (isOtherProduct(text) ? OTHER_KIND : null);
  if (known.size > 5000) known.clear();
  known.set(text, kind);
  return kind;
}

/** The kind an SSH server says it is: `SSH-2.0-HUAWEI-1.5`, `SSH-2.0-OpenSSH_9.2p1 Debian-2`. */
export const serverKind = (serverId: string): string | null => nameKind(serverId.replace(/^SSH-[\d.]+-/, ""));

// ---- What was seen at a connection -----------------------------------------

const SEEN_KEY = "rustremote.device.seen";
/** Kind and address by host id: another address may be another device. */
type Seen = Record<string, [kind: string, host: string]>;
let seen: Seen | null = null;
let cache = new WeakMap<Tree, ReadonlyMap<string, FoundKind>>();
let version = 0;
const listeners = new Set<() => void>();

function seenKinds(): Seen {
  if (seen) return seen;
  try {
    seen = (JSON.parse(localStorage.getItem(SEEN_KEY) ?? "null") as Seen | null) ?? {};
  } catch {
    seen = {};
  }
  return seen;
}

/** Remember what these hosts turned out to be, on this computer only. */
export function rememberKinds(list: { id: string; host: string; kind: string }[]) {
  const now = seenKinds();
  const news = list.filter(({ id, host, kind }) => now[id]?.[0] !== kind || now[id]?.[1] !== host);
  if (news.length === 0) return;
  seen = { ...now, ...Object.fromEntries(news.map(({ id, host, kind }) => [id, [kind, host]])) };
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(seen));
  } catch {
    // Then it is known until the app ends.
  }
  cache = new WeakMap();
  version++;
  for (const listener of listeners) listener();
}

/** For `useSyncExternalStore`: changes whenever a host was recognised. */
export const kindsVersion = () => version;
export function onKinds(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

// ---- The tree --------------------------------------------------------------

const GENERAL = ["linux", "rhel"];
const isNetwork = (id: string) => kindInfo(id)?.category === "network";

/** Kind of every host and folder that has one. */
export function deviceKinds(tree: Tree): ReadonlyMap<string, FoundKind> {
  const done = cache.get(tree);
  if (done) return done;
  const nodes = new Map(tree.nodes.map((n) => [n.id, n]));
  const folders = new Map<string, string | null>();
  /** What the nearest folder that names a kind says. */
  const above = (id: string | null): string | null => {
    const folder = nodes.get(id ?? "");
    if (!folder) return null;
    const before = folders.get(folder.id);
    if (before !== undefined) return before;
    const kind = nameKind([folder.name, ...folder.ownTags].join(" ")) ?? above(folder.parent);
    folders.set(folder.id, kind);
    return kind;
  };
  const found = new Map<string, FoundKind>();
  for (const node of tree.nodes) {
    if (node.deviceKind) {
      found.set(node.id, { id: node.deviceKind, from: "set" });
      continue;
    }
    if (node.isFolder) {
      const kind = above(node.id);
      if (kind) found.set(node.id, { id: kind, from: "name" });
      continue;
    }
    const name = nameKind([node.name, node.host ?? "", ...node.ownTags].join(" ")) ?? above(node.parent);
    const [kind, host] = seenKinds()[node.id] ?? [];
    // "pve01" says more than the Debian it runs on.
    const better = kind && host === (node.host ?? "") && !(GENERAL.includes(kind) && name && name !== OTHER_KIND && !isNetwork(name));
    if (better) found.set(node.id, { id: kind, from: "seen" });
    else if (name) found.set(node.id, { id: name, from: "name" });
  }
  cache.set(tree, found);
  return found;
}

export const kindOf = (tree: Tree, id: string): string | null => deviceKinds(tree).get(id)?.id ?? null;

// ---- What the tools can read ------------------------------------------------

const CONFIG: Record<string, ConfigKind> = { huawei: "huawei", juniper: "juniper", cisco: "cisco", nexus: "cisco", asa: "cisco", fortigate: "fortigate", paloalto: "paloalto" };
const NET: Record<string, NetKind> = { ...CONFIG, nexus: "nexus", arista: "arista", comware: "comware", arubacx: "arubacx", procurve: "aruba" };
const PAGE: Record<string, string> = { proxmox: "proxmox", idrac: "bmc", esxi: "vmware", nutanix: "prism", fortigate: "fortigate", paloalto: "paloalto" };

/** Its configuration can be read. */
export const configKind = (id: string | null | undefined): ConfigKind | null => CONFIG[id ?? ""] ?? null;
/** Its ports and neighbours can be read. */
export const netKind = (id: string | null | undefined): NetKind | null => NET[id ?? ""] ?? null;
/** The management page such a device has. */
export const pageKind = (id: string | null | undefined): string | null => PAGE[id ?? ""] ?? null;
/** Systems that are appliances: a Docker on them is none of ours. */
const NO_DOCKER = ["esxi", "idrac", "windows"];
/** Whether Docker may run on such a host; unknown hosts count. */
export const mayHaveDocker = (id: string | null | undefined): boolean => !id || !(isNetwork(id) || NO_DOCKER.includes(id));
/** Whether a host may be a Linux server; unknown hosts count. */
export const mayBeLinux = mayHaveDocker;
/** Whether a host may be a Windows server: it is known, or a remote desktop nothing else is known of. */
export const mayBeWindows = (id: string | null | undefined, protocol: string): boolean => id === "windows" || (!id && protocol === "rdp");
/** The kind behind the one a tool uses. */
export const fromNetKind = (id: NetKind): string => (id === "aruba" ? "procurve" : id);

/** A kind chosen for a tool is worth remembering where it was not known. */
export function learnKinds(tree: Tree, devices: { id: string; host: string; kind: string }[], as: (id: string | null) => string | null) {
  rememberKinds(devices.filter((d) => as(kindOf(tree, d.id)) !== d.kind).map((d) => ({ ...d, kind: fromNetKind(d.kind as NetKind) })));
}

/** Whether ready-made commands for `pack` are of use on a device of `kind`; null = nothing says against it. */
export function kindSpeaks(kind: string | null | undefined, pack: DeviceKind): boolean | null {
  if (!kind) return null;
  if (kind === pack.id) return true;
  // A switch has only its own commands; a server can be several things at once.
  return isNetwork(kind) || pack.category === "network" ? false : null;
}

