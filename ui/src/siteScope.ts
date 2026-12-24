// Which devices a search may ask: those of the folder the host is in, not every
// switch of every site. Plain logic, also run by `npm --prefix ui test`.
import type { Tree, TreeNode } from "./api";
import { hostsOf } from "./selection.ts";

export interface ScopeChoice {
  /** The folder. */
  id: string;
  /** Its name with those of the folders above it. */
  label: string;
  /** Devices in it. */
  count: number;
}

export interface Scopes {
  /** Folders around the host, the nearest first. */
  around: ScopeChoice[];
  /** All others that have devices. */
  others: ScopeChoice[];
  /** Devices in the whole list. */
  all: number;
}

/** `null` = the whole list, `undefined` = still to be chosen. */
export type Scope = string | null | undefined;

const index = (tree: Tree) => new Map(tree.nodes.map((n) => [n.id, n]));

/** The node itself if it is a folder, then every folder above it. */
function foldersAbove(nodes: ReadonlyMap<string, TreeNode>, id: string): TreeNode[] {
  const out: TreeNode[] = [];
  for (let at = nodes.get(id); at; at = nodes.get(at.parent ?? "")) if (at.isFolder) out.push(at);
  return out;
}

/** "Turkey / Ankara" */
export function pathOf(tree: Tree, id: string): string {
  return foldersAbove(index(tree), id)
    .map((f) => f.name)
    .reverse()
    .join(" / ");
}

/** The folders that can be chosen. `devices` are the hosts a tool can read, `near` is where it was started. */
export function scopesOf(tree: Tree, devices: Iterable<string>, near: string | null): Scopes {
  const nodes = index(tree);
  const counts = new Map<string, number>();
  let all = 0;
  for (const id of devices) {
    // The device itself is no reason to look into its folder.
    if (id === near) continue;
    all++;
    for (const folder of foldersAbove(nodes, id)) counts.set(folder.id, (counts.get(folder.id) ?? 0) + 1);
  }
  const choice = (folder: TreeNode): ScopeChoice => ({
    id: folder.id,
    label: foldersAbove(nodes, folder.id)
      .map((f) => f.name)
      .reverse()
      .join(" / "),
    count: counts.get(folder.id) ?? 0,
  });
  const around = near ? foldersAbove(nodes, near).filter((f) => counts.has(f.id)) : [];
  const inside = new Set(around.map((f) => f.id));
  const others = tree.nodes
    .filter((n) => n.isFolder && counts.has(n.id) && !inside.has(n.id))
    .map(choice)
    .sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true }));
  return { around: around.map(choice), others, all };
}

/**
 * Where a search starts: the folder chosen the last time if the host is in it,
 * else the nearest one with a device. Never the whole list by itself: a host in
 * Ankara has nothing to do with a switch in Almaty. `chosen`: what was chosen
 * for this folder before, for lists that keep the switches somewhere else.
 */
export function firstScope(scopes: Scopes, near: string | null, last: string | null, chosen: string | null = null): Scope {
  if (near) return (scopes.around.find((s) => s.id === last) ?? scopes.around[0] ?? scopes.others.find((s) => s.id === chosen))?.id;
  return scopes.others.find((s) => s.id === last)?.id ?? null;
}

/** Hosts in the scope. */
export const scopeHosts = (tree: Tree, scope: Scope): TreeNode[] => (scope === undefined ? [] : scope === null ? tree.nodes.filter((n) => !n.isFolder) : hostsOf(tree, [scope]));

const LAST_KEY = "rustremote.net.scope";
export const lastScope = (): string | null => localStorage.getItem(LAST_KEY);
const PLACES_KEY = "rustremote.net.scope.places";
function places(): Record<string, string> {
  try {
    return JSON.parse(localStorage.getItem(PLACES_KEY) ?? "{}") ?? {};
  } catch {
    return {};
  }
}
/** The folder chosen for hosts of this folder. */
export const chosenFor = (folder: string | null | undefined): string | null => (folder && places()[folder]) || null;
/** `folder`: the one of the host the search was started from. */
export function keepScope(scope: Scope, folder: string | null | undefined) {
  if (scope) localStorage.setItem(LAST_KEY, scope);
  else if (scope === null) localStorage.removeItem(LAST_KEY);
  if (scope && folder) localStorage.setItem(PLACES_KEY, JSON.stringify({ ...places(), [folder]: scope }));
}
