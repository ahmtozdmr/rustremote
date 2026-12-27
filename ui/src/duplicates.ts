// Hosts stored more than once. Plain logic, also run by `npm --prefix ui test`.
import type { Protocol, Tree, TreeNode } from "./api";
import { formatIp, parseIpv4, parseIpv6 } from "./ipCalc.ts";
import { fold } from "./search.ts";

export interface DuplicateHost {
  node: TreeNode;
  /** Names of the folders above, "Turkey / Ankara"; empty at the top of the list. */
  folder: string;
}

/** Entries that lead to the same place. */
export interface DuplicateGroup {
  key: string;
  protocol: Protocol;
  /** As shown: address and port, for web hosts the page. */
  address: string;
  /** At least two, in the order of the tree. */
  hosts: DuplicateHost[];
}

/** One spelling for the same name or IP address. */
function sameHost(text: string): string {
  const host = text.trim().toLowerCase().replace(/^\[(.*)\]$/, "$1").replace(/\.$/, "");
  const v6 = host.includes(":") ? parseIpv6(host) : null;
  if (v6 !== null) return formatIp(v6, 128);
  const v4 = parseIpv4(host);
  return v4 === null ? host : formatIp(v4, 32);
}

/** Where a host leads to, the same text for every spelling; null when that cannot be said. */
function placeOf(node: TreeNode): string | null {
  const host = node.host?.trim();
  // A serial port is a cable, not a device: many devices share it.
  if (!host || node.protocol === "serial") return null;
  if (node.protocol === "web") {
    // As `web_url` in the backend builds it: a full address has its own port.
    const text = host.includes("://") ? host : `https://${host}${node.port && node.port !== 443 ? `:${node.port}` : ""}`;
    try {
      const url = new URL(text);
      const port = url.port || (url.protocol === "http:" ? "80" : "443");
      // Two pages of one server are two places.
      return `${url.protocol}//${url.hostname.replace(/\.$/, "")}:${port}${url.pathname.replace(/\/+$/, "")}${url.search}${url.hash}`;
    } catch {
      return null;
    }
  }
  const address = sameHost(host);
  return `${address.includes(":") ? `[${address}]` : address}:${node.port ?? ""}`;
}

const inOrder = new Intl.Collator("en", { numeric: true });

/** All groups, by address. */
export function findDuplicates(tree: Tree): DuplicateGroup[] {
  const nodes = new Map(tree.nodes.map((node) => [node.id, node]));
  const groups = new Map<string, DuplicateGroup>();
  const walk = (ids: string[], folder: string) => {
    for (const id of ids) {
      const node = nodes.get(id);
      if (!node) continue;
      if (node.isFolder) {
        walk(node.children, folder ? `${folder} / ${node.name}` : node.name);
        continue;
      }
      const address = placeOf(node);
      if (address === null) continue;
      const key = `${node.protocol} ${address}`;
      const group = groups.get(key);
      if (group) group.hosts.push({ node, folder });
      else groups.set(key, { key, protocol: node.protocol, address, hosts: [{ node, folder }] });
    }
  };
  walk(tree.roots, "");
  return [...groups.values()].filter((group) => group.hosts.length > 1).sort((a, b) => inOrder.compare(a.address, b.address) || inOrder.compare(a.protocol, b.protocol));
}

/** Groups with the text in the address or in one of the entries; always whole groups. */
export function filterDuplicates(groups: DuplicateGroup[], text: string): DuplicateGroup[] {
  const wanted = fold(text.trim());
  if (!wanted) return groups;
  return groups.filter((group) => fold(group.address).includes(wanted) || group.hosts.some(({ node, folder }) => fold(node.name).includes(wanted) || fold(folder).includes(wanted)));
}

/** The entry has the only password of its own in its group. */
export const hasLastPassword = (group: DuplicateGroup, node: TreeNode): boolean => !!node.ownPassword && !group.hosts.some((host) => host.node.id !== node.id && host.node.ownPassword);
