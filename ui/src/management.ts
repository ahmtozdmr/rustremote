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
  { id: "proxmox_datacenter", label: "Proxmox Datacenter Manager", at: ":8443" },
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
  [/^(pdm|proxmox-?datacenter)\d*$/, "proxmox_datacenter"],
  [/^(pve|proxmox)\d*$/, "proxmox"],
  [/^(idrac|ilo|bmc)\d*$/, "bmc"],
  [/^(esxi?|vcenter|vcsa|vmware|vsphere)\d*$/, "vmware"],
  [/^(nutanix|prism|ahv)\d*$/, "prism"],
  [/^(fortigate|fgt|forti)\d*$/, "fortigate"],
  [/^(paloalto|palo)\d*$/, "paloalto"],
];

/** The page a host without one probably has, from its icon, tags and name. Only offered, never saved by itself. */
export function guessPage(node: Pick<TreeNode, "icon" | "tags" | "name">): string | null {
  const icon = node.icon ? BY_ICON[node.icon] : undefined;
  const named = byWord([...node.tags, node.name]);
  // Backup Server and Datacenter Manager have the Proxmox icon too.
  return icon && !named?.startsWith(icon) ? icon : named;
}

/** Ports that only one product uses. */
const BY_PORT: Record<string, string> = { "8006": "proxmox", "8007": "proxmox_backup", "9440": "prism" };

/** The product behind a web host: as above, then from its address (`https://vcenter.example.com`, `https://192.0.2.9:9440`). */
export function guessWebPage(node: Pick<TreeNode, "icon" | "tags" | "name" | "host">): string | null {
  const known = guessPage(node);
  if (known || !node.host) return known;
  try {
    const url = new URL(node.host.includes("://") ? node.host : `https://${node.host}`);
    // Only the name of the server itself: "wiki.vmware.example.com" is no vCenter.
    return BY_PORT[url.port] ?? byWord([url.hostname.split(".")[0]]);
  } catch {
    return null;
  }
}

function byWord(texts: string[]): string | null {
  // "pve-01" and "ankara_pve1", but not "improve".
  for (const text of texts) {
    for (const word of text.toLowerCase().split(/[^a-z0-9]+/)) {
      const hit = BY_WORD.find(([pattern]) => pattern.test(word));
      if (hit) return hit[1];
    }
  }
  return null;
}
