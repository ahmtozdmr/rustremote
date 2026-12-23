// Management pages of SSH hosts. The list mirrors crates/core/src/management.rs, which builds the address that is opened.
import type { TreeNode } from "./api";

interface Page {
  id: string;
  /** Product names, the same in every language. */
  label: string;
  /** Shown beside the name. */
  at: string;
}

export const PAGES: Page[] = [
  { id: "proxmox", label: "Proxmox VE", at: ":8006" },
  { id: "proxmox_backup", label: "Proxmox Backup", at: ":8007" },
  { id: "bmc", label: "iDRAC / iLO", at: ":443" },
  { id: "vmware", label: "ESXi / vCenter", at: "/ui" },
  { id: "prism", label: "Nutanix Prism", at: ":9440" },
  { id: "fortigate", label: "FortiGate", at: ":443" },
  { id: "paloalto", label: "Palo Alto", at: ":443" },
];

export const isKnownPage = (stored: string) => PAGES.some((page) => page.id === stored);

/** What to call the stored page, and its address beside the name. */
export function pageText(stored: string): { label: string; at: string } | null {
  return PAGES.find((page) => page.id === stored) ?? null;
}

const BY_ICON: Record<string, string> = { proxmox: "proxmox", vmware: "vmware", nutanix: "prism", idrac: "bmc", ilo: "bmc", fortigate: "fortigate" };
const BY_WORD: [RegExp, string][] = [
  [/^(pbs|proxmox-?backup)\d*$/, "proxmox_backup"],
  [/^(pve|proxmox)\d*$/, "proxmox"],
  [/^(idrac|ilo|bmc)\d*$/, "bmc"],
  [/^(esxi?|vcenter|vcsa|vmware)\d*$/, "vmware"],
  [/^(nutanix|prism|ahv)\d*$/, "prism"],
  [/^(fortigate|fgt|forti)\d*$/, "fortigate"],
  [/^(paloalto|palo)\d*$/, "paloalto"],
];

/** The page a host without one probably has, from its icon, tags and name. Only offered, never saved by itself. */
export function guessPage(node: Pick<TreeNode, "icon" | "tags" | "name">): string | null {
  const icon = node.icon && BY_ICON[node.icon];
  if (icon) return icon;
  // "pve-01" and "ankara_pve1", but not "improve".
  for (const text of [...node.tags, node.name]) {
    for (const word of text.toLowerCase().split(/[^a-z0-9]+/)) {
      const hit = BY_WORD.find(([pattern]) => pattern.test(word));
      if (hit) return hit[1];
    }
  }
  return null;
}
