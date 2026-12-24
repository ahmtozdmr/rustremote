// Shared host lists beside the personal tree. Plain logic, also run by `npm --prefix ui test`.
import type { Tree, TreeNode } from "./api";

export type TeamLocation = { kind: "folder"; path: string } | { kind: "sftp"; host: string; port: number; path: string; fingerprint: string };

/** Login at the SFTP server of a list. */
export interface TeamStoreLogin {
  username: string;
  password: string;
  keyPath: string | null;
}

/** Where a list is or shall be, as typed. */
export type TeamPlace = { kind: "folder"; path: string } | { kind: "sftp"; host: string; port: number; path: string; login: TeamStoreLogin };

export interface TeamList {
  id: string;
  name: string;
  location: TeamLocation;
  /** Account at the SFTP server. */
  account: string | null;
  rev: number;
  hosts: number;
  /** Unix seconds, clock of the administrator. */
  savedAt: number | null;
  syncedAt: number | null;
  isAdmin: boolean;
  admins: { name: string; code: string }[];
  /** Why the last look at the store failed. */
  problem: { code: string; message: string } | null;
}

export interface TeamState {
  /** Name of this person in their teams; null before they founded a list. */
  myName: string | null;
  lists: TeamList[];
  /** The hosts of all lists; the roots are the lists. */
  tree: Tree;
  ownLogins: string[];
}

/** How a team host is logged in to. */
export type TeamLogin = { kind: "own"; username?: string | null } | { kind: "domain"; domain: string };

export interface TeamHost {
  list: string;
  login: TeamLogin;
  description: string | null;
  username: string;
  hasPassword: boolean;
  keyPath: string | null;
  domainReady: boolean;
  /** The address the stored login was used for, if it is another one now. */
  oldAddress: string | null;
}

/** The personal tree with the lists below it. Team nodes carry the id of their list. */
export function withTeam(own: Tree, team: Tree | null): Tree {
  if (!team || team.roots.length === 0) return own;
  const nodes = new Map(team.nodes.map((node) => [node.id, node]));
  const marked: TreeNode[] = [];
  const walk = (ids: string[], list: string) => {
    for (const id of ids) {
      const node = nodes.get(id);
      if (!node) continue;
      marked.push({ ...node, team: list });
      walk(node.children, list);
    }
  };
  for (const root of team.roots) walk([root], root);
  return { roots: [...own.roots, ...team.roots], nodes: [...own.nodes, ...marked] };
}

/** The tree with these folders opened or closed; the same object when none of them is in it. */
export function withExpanded(tree: Tree, ids: ReadonlySet<string>, expanded: boolean): Tree {
  if (!tree.nodes.some((node) => ids.has(node.id))) return tree;
  return { ...tree, nodes: tree.nodes.map((node) => (ids.has(node.id) ? { ...node, expanded } : node)) };
}

/** Age in the largest unit that fits; `n` 0 = less than a minute. */
export function age(seconds: number): { unit: "minutes" | "hours" | "days"; n: number } {
  const minutes = Math.max(0, Math.floor(seconds / 60));
  if (minutes < 60) return { unit: "minutes", n: minutes };
  const hours = Math.floor(minutes / 60);
  return hours < 48 ? { unit: "hours", n: hours } : { unit: "days", n: Math.floor(hours / 24) };
}

/** The list that was brought up to date the longest time ago, and whether one has a problem. */
export function teamSummary(lists: TeamList[]): { syncedAt: number | null; problem: boolean } | null {
  if (lists.length === 0) return null;
  const times = lists.map((list) => list.syncedAt ?? 0);
  const oldest = Math.min(...times);
  return { syncedAt: oldest || null, problem: lists.some((list) => list.problem) };
}
