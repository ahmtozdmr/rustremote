// Rules of smart folders. Plain logic, also run by `npm --prefix ui test`.
//
// "ssh + #proxmox + 10.20.*": every part joined by "+" must fit. "a | b" fits
// either way, "-a" fits everything else. A part is a protocol, "#tag", "/folder",
// an address (whole, its beginning, with "*", or a network such as 10.20.0.0/16)
// or a text in the name, address or tags.
import type { Protocol, Tree, TreeNode } from "./api";
import { fold } from "./search.ts";
import { tagKey } from "./tags.ts";

/** A host with the names of the folders it is in. */
interface Candidate {
  node: TreeNode;
  name: string;
  address: string;
  folders: string[];
}
type Test = (host: Candidate) => boolean;

const PROTOCOLS: Protocol[] = ["ssh", "sftp", "rdp", "vnc", "web", "serial"];

/** Address without scheme, user, path and port; web hosts store a URL. */
export function plainAddress(host: string): string {
  const rest = host.trim().replace(/^[a-z][a-z\d+.-]*:\/\//i, "").replace(/[/?#].*$/, "").replace(/^.*@/, "");
  const v6 = /^\[([^\]]*)\]/.exec(rest);
  if (v6) return v6[1]!.toLowerCase();
  return (rest.split(":").length === 2 ? rest.replace(/:\d*$/, "") : rest).toLowerCase();
}

function ipv4(text: string): number | null {
  const parts = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(text)?.slice(1).map(Number);
  if (!parts || parts.some((n) => n > 255)) return null;
  return parts.reduce((sum, n) => sum * 256 + n, 0);
}

/** Compares a whole text; "*" stands for anything. */
function wildcard(pattern: string): (text: string) => boolean {
  const source = pattern.split("*").map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(".*");
  const regex = new RegExp(`^${source}$`, "s");
  return (text) => regex.test(text);
}

function atom(raw: string): Test | null {
  const text = raw.trim();
  if (/^[-!]/.test(text)) {
    const inner = atom(text.slice(1));
    return inner && ((host) => !inner(host));
  }
  if (text.startsWith("#")) {
    const fits = wildcard(tagKey(text.slice(1).trim()));
    return text.length > 1 ? (host) => host.node.tags.some((tag) => fits(tagKey(tag))) : null;
  }
  if (text.startsWith("/")) {
    const fits = wildcard(fold(text.slice(1).trim()));
    return text.length > 1 ? (host) => host.folders.some(fits) : null;
  }
  if (!text) return null;
  const word = fold(text);
  if ((PROTOCOLS as string[]).includes(word)) return (host) => host.node.protocol === word;

  const network = /^([\d.]+)\/(\d{1,2})$/.exec(text);
  const base = network && ipv4(network[1]!);
  if (network && base !== null) {
    const size = 2 ** (32 - Number(network[2]));
    if (size < 1) return () => false;
    return ({ address }) => {
      const ip = ipv4(address);
      return ip !== null && Math.floor(ip / size) === Math.floor(base / size);
    };
  }
  // 10.0.0.1 must not find 10.0.0.10.
  if (ipv4(text) !== null) return (host) => host.address === text || host.name === text;
  if (text.includes("*")) {
    const fits = wildcard(word);
    return (host) => fits(host.name) || fits(host.address) || host.node.tags.some((tag) => fits(fold(tag)));
  }
  const tagged = (host: Candidate) => host.node.tags.some((tag) => fold(tag) === word);
  if (/^\d+\.[\d.]*$/.test(text)) return (host) => host.address.startsWith(text) || host.name.includes(text) || tagged(host);
  return (host) => host.name.includes(word) || host.address.includes(word) || tagged(host);
}

/** The test a rule stands for; `null` when it says nothing yet, so that no rule never means every host. */
function parse(query: string): Test | null {
  const all: Test[] = [];
  for (const part of query.split("+")) {
    const any = part.split("|").flatMap((text) => atom(text) ?? []);
    if (any.length > 0) all.push((host) => any.some((test) => test(host)));
  }
  return all.length > 0 ? (host) => all.every((test) => test(host)) : null;
}

/** Hosts that fit each rule, in the order of the tree. */
export function smartHosts(tree: Tree, queries: string[]): TreeNode[][] {
  const tests = queries.map(parse);
  const found: TreeNode[][] = queries.map(() => []);
  if (!tests.some(Boolean)) return found;
  const byId = new Map(tree.nodes.map((n) => [n.id, n]));
  const walk = (ids: string[], folders: string[]) => {
    for (const id of ids) {
      const node = byId.get(id);
      if (!node) continue;
      if (node.isFolder) {
        walk(node.children, [...folders, fold(node.name)]);
        continue;
      }
      const host = { node, name: fold(node.name), address: plainAddress(node.host ?? ""), folders };
      tests.forEach((test, i) => test?.(host) && found[i]!.push(node));
    }
  };
  walk(tree.roots, []);
  return found;
}

/** `query` with one more part, or without it when it is there already. */
export function togglePart(query: string, part: string): string {
  const parts = query.split("+").map((p) => p.trim()).filter(Boolean);
  const rest = parts.filter((p) => tagKey(p) !== tagKey(part));
  return (rest.length < parts.length ? rest : [...parts, part]).join(" + ");
}

export const hasPart = (query: string, part: string): boolean => query.split("+").some((p) => tagKey(p.trim()) === tagKey(part));
