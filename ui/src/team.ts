// Shared host lists beside the personal tree. Plain logic, also run by `npm --prefix ui test`.
import type { Settings, Tree, TreeNode } from "./api";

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
  /** Confirmed by an administrator, has asked for it, or only reads. */
  role: "admin" | "member" | "asked" | "reader";
  /** Code of this person's key, to compare on the telephone. */
  myCode: string | null;
  /** Members may propose changes. */
  proposals: boolean;
  /** Requests this person has to answer. */
  requests: number;
  /** Folders and hosts with a second version. */
  conflicts: number;
  /** Logins several people use without seeing the password. */
  shared: SharedLogin[];
  /** Known to the administrators, but without the key for shared passwords. */
  noKey: boolean;
  /** Somebody has a key for shared passwords they should not have, or lacks one, until the next save. */
  unfit: boolean;
  /** Connections to the hosts of the list are reported to the administrators. */
  usageLog: boolean;
  /** `spare`: no person but a spare key in a file. */
  admins: { name: string; code: string; spare: boolean }[];
  /** Why the last look at the store failed. */
  problem: { code: string; message: string } | null;
}

/** What a file with a code leads to: an invitation or a spare key. */
export interface TeamFound {
  name: string;
  location: TeamLocation;
  /** The folder as it was found on this computer. */
  folder: string | null;
  /** The list is on this computer already. */
  known: boolean;
}

export interface TeamState {
  /** Name of this person in their teams; null before they founded a list. */
  myName: string | null;
  lists: TeamList[];
  /** The hosts of all lists; the roots are the lists. */
  tree: Tree;
  ownLogins: string[];
}

/**
 * Menus and the bar on the left offer the team lists: switched on in the settings, or
 * somebody has a list. `unread`: the lists could not be loaded, so there may be one.
 */
export const teamOffered = (setting: boolean, team: Pick<TeamState, "lists"> | null, unread: boolean): boolean => setting || unread || !!team?.lists.length;

/** How a team host is logged in to. */
export type TeamLogin = { kind: "own"; username?: string | null } | { kind: "domain"; domain: string } | { kind: "shared"; login: string };

export interface SharedLogin {
  id: string;
  name: string;
  username: string;
  /** Name of its group. */
  group: string;
  /** This person can use it. */
  open: boolean;
}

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
  /** The address the person's domain password would go to for the first time. */
  firstAddress: string | null;
  /** `problem`: code of the error that keeps it from being used now; `days` goes with it. */
  shared: { name: string; username: string; problem: string | null; days: number } | null;
}

/** A folder or host as it is in the list. */
export interface TeamNode {
  parent?: string | null;
  order: number;
  name: string;
  type: "folder" | "host";
  host?: string;
  port?: number | null;
  description?: string | null;
  settings: Settings;
  /** Missing: that of the folder. */
  login?: TeamLogin | null;
  icon?: string | null;
  tags?: string[];
}

/** One changed folder or host; `old` null = new, `new` null = deleted. */
export interface TeamChange {
  id: string;
  old: TeamNode | null;
  new: TeamNode | null;
  /** Folders as text; empty = the list itself. */
  oldFolder: string;
  newFolder: string;
  /** The list has changed since the proposal was made. */
  stale: boolean;
  /** Hosts that are deleted with it. */
  hosts: number;
}

export interface TeamRequest {
  id: string;
  name: string;
  code: string;
  at: number;
  /** Asks to be confirmed; otherwise it proposes changes. */
  join: boolean;
  note: string;
  changes: TeamChange[];
  /** Shared logins that would be sent to another place than now. */
  sends: { host: string; address: string; login: string }[];
}

export interface TeamPerson {
  key: string;
  name: string;
  code: string;
  admin: boolean;
  /** No person but a spare key in a file. */
  spare: boolean;
  me: boolean;
  /** Ids of the groups of shared logins they are in. */
  groups: string[];
  /** Their program has given a key for shared passwords. */
  hasKey: boolean;
  /** Names of the spare keys they made. */
  spares: string[];
  /** Names of the shared logins whose password they could know. */
  knows: string[];
}

/** Shared logins used by the same people. Administrators can use every group. */
export interface TeamGroup {
  id: string;
  name: string;
  people: number;
  logins: {
    id: string;
    group: string;
    name: string;
    username: string;
    changedAt: number;
    changedBy: string;
    hosts: number;
    /** People who may not use it any more but could have known the password. */
    knownTo: string[];
    /** Administrator who set another password at the same time. */
    rival: string | null;
  }[];
}

export interface TeamUsage {
  /** The latest first. */
  uses: { who: string; host: string; at: number }[];
  /** Older ones were left out. */
  more: boolean;
}

export interface TeamDetails {
  conflicts: { keptBy: string; otherBy: string; change: TeamChange }[];
  requests: TeamRequest[];
  people: TeamPerson[];
  trash: { id: string; name: string; isFolder: boolean; at: number; by: string }[];
  /** This person's own requests; `accepted` null = not answered yet. */
  sent: { id: string; at: number; join: boolean; note: string; names: string[]; accepted: boolean | null }[];
  groups: TeamGroup[];
  /** After so many days without a look at the list its shared passwords cannot be used; 0 = always. */
  offlineDays: number;
}

export interface TeamPast {
  id: string;
  rev: number;
  at: number;
  by: string;
  hosts: number;
  changes: { what: "added" | "changed" | "moved" | "deleted"; name: string }[];
  /** All changes; `changes` has the first of them. */
  count: number;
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

/** The list that was brought up to date the longest time ago, whether one has a problem, and what waits for this person. */
export function teamSummary(lists: TeamList[]): { syncedAt: number | null; problem: boolean; todo: number } | null {
  if (lists.length === 0) return null;
  const times = lists.map((list) => list.syncedAt ?? 0);
  const oldest = Math.min(...times);
  return { syncedAt: oldest || null, problem: lists.some((list) => list.problem), todo: lists.reduce((sum, list) => sum + todo(list), 0) };
}

/** Requests and double versions an administrator has to look at. */
export const todo = (list: TeamList) => (list.isAdmin ? list.requests + list.conflicts : 0);

/** Losing this computer would leave the list without anybody who can change it. */
export const needsSpare = (list: TeamList) => list.isAdmin && list.admins.length === 1;

/** What this person can do with the hosts of a list: change them, propose changes, or nothing. */
export function rightIn(list: TeamList | undefined): "edit" | "propose" | null {
  if (list?.isAdmin) return "edit";
  return list?.role === "member" && list.proposals ? "propose" : null;
}

/** From this many hosts on, their number has to be typed to delete them. */
export const MANY_HOSTS = 10;

/** Hosts in these nodes, each counted once. */
export function hostCount(tree: Tree, ids: readonly string[]): number {
  const nodes = new Map(tree.nodes.map((node) => [node.id, node]));
  const seen = new Set<string>();
  const walk = (id: string): number => {
    const node = nodes.get(id);
    if (!node || seen.has(id)) return 0;
    seen.add(id);
    return node.isFolder ? node.children.reduce((sum, child) => sum + walk(child), 0) : 1;
  };
  return ids.reduce((sum, id) => sum + walk(id), 0);
}

/** The neighbour in front of which nodes land that are dropped at `index` among `children`. */
export function dropBefore(children: readonly string[], index: number | null, moved: readonly string[]): string | null {
  if (index === null) return null;
  return children.slice(index).find((id) => !moved.includes(id)) ?? null;
}

/** A field that differs, as plain values; null = nothing or taken from the folder. */
export interface FieldDiff {
  /** `name`, `host`, `folder`, `login`…, or the name of a setting. */
  field: string;
  old: unknown;
  new: unknown;
}

/** Fields of a node in the order they are shown. */
function fieldsOf(node: TeamNode | null, folder: string): Map<string, unknown> {
  const out = new Map<string, unknown>();
  if (!node) return out;
  out.set("name", node.name);
  if (node.type === "host") {
    out.set("host", node.host);
    out.set("port", node.port);
  }
  out.set("folder", folder);
  out.set("login", node.login);
  out.set("description", node.description);
  out.set("tags", node.tags?.length ? node.tags : null);
  out.set("icon", node.icon);
  for (const [name, value] of Object.entries(node.settings)) out.set(name, value && typeof value === "object" && "value" in value ? value.value : null);
  return out;
}

/** What is different between two versions. Of a new or deleted node: everything it says. */
export function nodeDiff(change: Pick<TeamChange, "old" | "new" | "oldFolder" | "newFolder">): FieldDiff[] {
  const before = fieldsOf(change.old, change.oldFolder);
  const after = fieldsOf(change.new, change.newFolder);
  const names = new Set([...before.keys(), ...after.keys()]);
  return [...names]
    .map((field) => ({ field, old: before.get(field) ?? null, new: after.get(field) ?? null }))
    .filter((diff) => JSON.stringify(diff.old) !== JSON.stringify(diff.new) && !(diff.old === null && diff.new === "") && !(diff.new === null && diff.old === ""));
}
