import type { VirtualInventory, VirtualRow, VirtualSelection, VirtualSource } from "./api";

/** Port of a Datacenter Manager; a node of Proxmox VE has 8006. */
const DATACENTER_PORT = "8443";

export const SOURCES: { id: VirtualSource; label: string; page: string; user: string }[] = [
  { id: "proxmox", label: "Proxmox", page: "proxmox", user: "monitor@pve!rustremote" },
  { id: "proxmox_datacenter", label: "Proxmox Datacenter Manager", page: "proxmox_datacenter", user: "monitor@pdm!rustremote" },
  { id: "vmware", label: "VMware", page: "vmware", user: "administrator@vsphere.local" },
  { id: "nutanix", label: "Nutanix", page: "prism", user: "admin" },
];

/** What the user chooses from. A Datacenter Manager is a Proxmox too, its port tells which one it is. */
export const CHOICES = SOURCES.filter((source) => source.id !== "proxmox_datacenter");

const portOf = (address: string) => /^(?:\w+:\/\/)?(?:\[[^\]]*\]|[^:/?#]*):(\d+)(?:[/?#]|$)/.exec(address.trim())?.[1] ?? null;

/** The system behind an address: `chosen`, unless the port says that it is a Datacenter Manager. */
export function sourceAt(chosen: VirtualSource, address: string): VirtualSource {
  if (!isProxmox(chosen)) return chosen;
  return portOf(address) === DATACENTER_PORT ? "proxmox_datacenter" : "proxmox";
}

/** Address to start with for a host: that of a Datacenter Manager gets its port. */
export function startAddress(source: VirtualSource, host: string): string {
  if (source !== "proxmox_datacenter" || sourceAt(source, host) === source) return host;
  const bare = host.trim().replace(/^\w+:\/\//, "").replace(/[/?#].*$/, "");
  const name = bare.split(":").length > 2 && !bare.startsWith("[") ? `[${bare}]` : portOf(bare) ? bare.replace(/:\d+$/, "") : bare;
  return `${name}:${DATACENTER_PORT}`;
}

/** Whether the address has no port, so that the usual one is tried. */
export const withoutPort = (address: string) => portOf(address) === null;

/** Systems of Proxmox: they know API tokens. */
export const isProxmox = (source: VirtualSource) => source.startsWith("proxmox");

/** System behind the management page of a host. */
export const sourceOfPage = (page: string | null | undefined): VirtualSource | null => SOURCES.find((source) => source.page === page)?.id ?? null;

/** Lists of the import window, in their order. */
export const VIRTUAL_TABS = ["new", "no_address", "changed", "exists", "deleted", "same", "gone"] as const;
export type VirtualTab = (typeof VIRTUAL_TABS)[number];

/** What the user has picked so far. */
export interface Picks {
  /** Rows to add. */
  add: ReadonlySet<string>;
  rename: ReadonlySet<string>;
  readdress: ReadonlySet<string>;
  /** Addresses typed, or picked from several. */
  hosts: Readonly<Record<string, string>>;
  /** SSH or RDP, where the user has changed it. */
  protocols: Readonly<Record<string, "ssh" | "rdp">>;
  /** Names typed for the list here. */
  names: Readonly<Record<string, string>>;
}

export function tabOf(row: VirtualRow): Exclude<VirtualTab, "gone"> {
  return row.status === "new" && row.addresses.length === 0 ? "no_address" : row.status;
}

export function rowsOf(inventory: VirtualInventory, tab: VirtualTab, query = ""): VirtualRow[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return inventory.rows.filter((row) => {
    if (tabOf(row) !== tab) return false;
    const text = [row.name, row.cluster ?? "", row.node, row.vmid ?? "", ...row.addresses, ...row.tags].join(" ").toLocaleLowerCase();
    return words.every((word) => text.includes(word));
  });
}

export function tabCount(inventory: VirtualInventory, tab: VirtualTab): number {
  return tab === "gone" ? inventory.gone.length : rowsOf(inventory, tab).length;
}

/** New ones with an address and every change are picked; nothing else is. */
export function firstPicks(inventory: VirtualInventory): Picks {
  const keys = (test: (row: VirtualRow) => unknown) => new Set(inventory.rows.filter(test).map((row) => row.key));
  return { add: keys((row) => tabOf(row) === "new"), rename: keys((row) => row.rename), readdress: keys((row) => row.readdress), hosts: {}, protocols: {}, names: {} };
}

/** The picks after a cluster was read again: what the user has decided stays, a row that is in another list now starts afresh. */
export function keptPicks(before: VirtualInventory, after: VirtualInventory, picks: Picks): Picks {
  const old = new Map(before.rows.map((row) => [row.key, row]));
  const fresh = firstPicks(after);
  const same = (row: VirtualRow) => {
    const was = old.get(row.key);
    return !!was && tabOf(was) === tabOf(row);
  };
  const keep = (now: ReadonlySet<string>, then: ReadonlySet<string>) => new Set(after.rows.filter((row) => (same(row) ? then : now).has(row.key)).map((row) => row.key));
  // An address typed by hand gives way to a real one.
  const typed = after.rows.filter((row) => picks.hosts[row.key] !== undefined && (row.addresses.length === 0 || row.addresses.includes(picks.hosts[row.key])));
  return {
    add: keep(fresh.add, picks.add),
    rename: keep(fresh.rename, picks.rename),
    readdress: keep(fresh.readdress, picks.readdress),
    hosts: Object.fromEntries(typed.map((row) => [row.key, picks.hosts[row.key]])),
    protocols: picks.protocols,
    names: picks.names,
  };
}

export function hostOf(row: VirtualRow, picks: Picks): string {
  return (picks.hosts[row.key] ?? row.addresses[0] ?? "").trim();
}

/** The name typed for a row, `null` when it keeps its own. */
export function newNameOf(row: VirtualRow, picks: Picks): string | null {
  const name = picks.names[row.key]?.trim();
  return name && name !== row.name ? name : null;
}

/** SSH, or RDP for Windows, unless the user has chosen the other one. */
export function protocolOf(row: VirtualRow, picks: Picks): "ssh" | "rdp" {
  return picks.protocols[row.key] ?? (row.windows ? "rdp" : "ssh");
}

/** `set` with `keys` added or taken out. */
export function toggled(set: ReadonlySet<string>, keys: string[], on: boolean): Set<string> {
  const next = new Set(set);
  for (const key of keys) {
    if (on) next.add(key);
    else next.delete(key);
  }
  return next;
}

/** What is sent: a row without an address cannot be added. */
export function selectionOf(inventory: VirtualInventory, picks: Picks): Pick<VirtualSelection, "add" | "rename" | "readdress"> {
  const add = inventory.rows.filter((row) => picks.add.has(row.key) && hostOf(row, picks));
  return { add: add.map((row) => ({ key: row.key, host: hostOf(row, picks), protocol: picks.protocols[row.key] ?? null, name: newNameOf(row, picks) })), rename: [...picks.rename], readdress: [...picks.readdress] };
}

/** Rows this selection changes or adds. */
export function changeCount(selection: Pick<VirtualSelection, "add" | "rename" | "readdress">): number {
  return selection.add.length + new Set([...selection.rename, ...selection.readdress]).size;
}
