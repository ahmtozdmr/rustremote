import type { ProxmoxInventory, ProxmoxRow, ProxmoxSelection } from "./api";

/** Lists of the import window, in their order. */
export const PROXMOX_TABS = ["new", "no_address", "changed", "exists", "deleted", "same", "gone"] as const;
export type ProxmoxTab = (typeof PROXMOX_TABS)[number];

/** What the user has picked so far. */
export interface Picks {
  /** Rows to add. */
  add: ReadonlySet<string>;
  rename: ReadonlySet<string>;
  readdress: ReadonlySet<string>;
  /** Addresses typed, or picked from several. */
  hosts: Readonly<Record<string, string>>;
}

export function tabOf(row: ProxmoxRow): Exclude<ProxmoxTab, "gone"> {
  return row.status === "new" && row.addresses.length === 0 ? "no_address" : row.status;
}

export function rowsOf(inventory: ProxmoxInventory, tab: ProxmoxTab, query = ""): ProxmoxRow[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return inventory.rows.filter((row) => {
    if (tabOf(row) !== tab) return false;
    const text = [row.name, row.node, row.vmid ?? "", ...row.addresses, ...row.tags].join(" ").toLocaleLowerCase();
    return words.every((word) => text.includes(word));
  });
}

export function tabCount(inventory: ProxmoxInventory, tab: ProxmoxTab): number {
  return tab === "gone" ? inventory.gone.length : rowsOf(inventory, tab).length;
}

/** New ones with an address and every change are picked; nothing else is. */
export function firstPicks(inventory: ProxmoxInventory): Picks {
  const keys = (test: (row: ProxmoxRow) => unknown) => new Set(inventory.rows.filter(test).map((row) => row.key));
  return { add: keys((row) => tabOf(row) === "new"), rename: keys((row) => row.rename), readdress: keys((row) => row.readdress), hosts: {} };
}

export function hostOf(row: ProxmoxRow, picks: Picks): string {
  return (picks.hosts[row.key] ?? row.addresses[0] ?? "").trim();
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
export function selectionOf(inventory: ProxmoxInventory, picks: Picks): Pick<ProxmoxSelection, "add" | "rename" | "readdress"> {
  const add = inventory.rows.filter((row) => picks.add.has(row.key) && hostOf(row, picks));
  return { add: add.map((row) => ({ key: row.key, host: hostOf(row, picks) })), rename: [...picks.rename], readdress: [...picks.readdress] };
}

/** Rows this selection changes or adds. */
export function changeCount(selection: Pick<ProxmoxSelection, "add" | "rename" | "readdress">): number {
  return selection.add.length + new Set([...selection.rename, ...selection.readdress]).size;
}
