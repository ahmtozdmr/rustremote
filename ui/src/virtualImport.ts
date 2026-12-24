import type { VirtualInventory, VirtualRow, VirtualSelection, VirtualSource } from "./api";

export const SOURCES: { id: VirtualSource; label: string; page: string; user: string }[] = [
  { id: "proxmox", label: "Proxmox VE", page: "proxmox", user: "monitor@pve!rustremote" },
  { id: "vmware", label: "VMware", page: "vmware", user: "administrator@vsphere.local" },
  { id: "nutanix", label: "Nutanix", page: "prism", user: "admin" },
];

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
}

export function tabOf(row: VirtualRow): Exclude<VirtualTab, "gone"> {
  return row.status === "new" && row.addresses.length === 0 ? "no_address" : row.status;
}

export function rowsOf(inventory: VirtualInventory, tab: VirtualTab, query = ""): VirtualRow[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return inventory.rows.filter((row) => {
    if (tabOf(row) !== tab) return false;
    const text = [row.name, row.node, row.vmid ?? "", ...row.addresses, ...row.tags].join(" ").toLocaleLowerCase();
    return words.every((word) => text.includes(word));
  });
}

export function tabCount(inventory: VirtualInventory, tab: VirtualTab): number {
  return tab === "gone" ? inventory.gone.length : rowsOf(inventory, tab).length;
}

/** New ones with an address and every change are picked; nothing else is. */
export function firstPicks(inventory: VirtualInventory): Picks {
  const keys = (test: (row: VirtualRow) => unknown) => new Set(inventory.rows.filter(test).map((row) => row.key));
  return { add: keys((row) => tabOf(row) === "new"), rename: keys((row) => row.rename), readdress: keys((row) => row.readdress), hosts: {}, protocols: {} };
}

export function hostOf(row: VirtualRow, picks: Picks): string {
  return (picks.hosts[row.key] ?? row.addresses[0] ?? "").trim();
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
  return { add: add.map((row) => ({ key: row.key, host: hostOf(row, picks), protocol: picks.protocols[row.key] ?? null })), rename: [...picks.rename], readdress: [...picks.readdress] };
}

/** Rows this selection changes or adds. */
export function changeCount(selection: Pick<VirtualSelection, "add" | "rename" | "readdress">): number {
  return selection.add.length + new Set([...selection.rename, ...selection.readdress]).size;
}
