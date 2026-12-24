// Questions to a firewall and packet captures: which hosts can be asked, and the
// filter of a capture. Plain logic, also run by `npm --prefix ui test`.
import type { FirewallKind, PolicyAnswer, QueryResult, StoredRule, Tree, TreeNode } from "./api";
import { canRun } from "./bulkRun.ts";
import { configFileName, guessKinds } from "./configBackup.ts";
import { deviceKinds } from "./deviceKind.ts";

export const FIREWALL_KINDS: FirewallKind[] = ["fortigate", "paloalto", "juniper"];

export interface FirewallChoice {
  /** Hosts whose name, folder or tag says so. A Juniper switch is among them. */
  known: { node: TreeNode; kind: FirewallKind }[];
  /** SSH hosts of which nobody has said what they are. */
  others: TreeNode[];
}

/** SSH hosts, the firewalls among them apart, both by name. */
export function firewallsOf(tree: Tree): FirewallChoice {
  const hosts = tree.nodes.filter(canRun).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
  const kinds = guessKinds(tree, hosts);
  const all = deviceKinds(tree);
  const choice: FirewallChoice = { known: [], others: [] };
  for (const node of hosts) {
    const kind = FIREWALL_KINDS.find((k) => k === kinds.get(node.id));
    if (kind) choice.known.push({ node, kind });
    // A server that is known as one has no rules to ask for.
    else if (!["set", "seen"].includes(all.get(node.id)?.from ?? "")) choice.others.push(node);
  }
  return choice;
}

export type CaptureProtocol = "any" | "tcp" | "udp" | "icmp";

export interface FilterForm {
  /** Addresses the traffic is from or to. */
  a: string;
  b: string;
  port: string;
  protocol: CaptureProtocol;
  /** Written by hand instead of made of the fields above; null = not. */
  own: string | null;
  /** Leave the SSH connection out over which the capture itself is printed. */
  withoutSsh: boolean;
}

/** The filter in the words of tcpdump; empty = everything. */
export function captureFilter(form: FilterForm, sshPort: number): string {
  const parts: string[] = [];
  if (form.own !== null) {
    const own = form.own.trim();
    if (own) parts.push(form.withoutSsh && /\bor\b|\|\|/i.test(own) ? `(${own})` : own);
  } else {
    for (const host of [form.a, form.b]) if (host.trim()) parts.push(`host ${host.trim()}`);
    if (form.protocol !== "any") parts.push(form.protocol);
    // A ping has no port.
    if (form.port.trim() && form.protocol !== "icmp") parts.push(`port ${form.port.trim()}`);
  }
  // Every printed packet would make new ones to capture.
  if (form.withoutSsh) parts.push(`not port ${sshPort}`);
  return parts.join(" and ");
}

/** The filter asks for the very port that is left out: nothing would be captured. */
export const wantsSsh = (form: FilterForm, sshPort: number): boolean => form.own === null && form.port.trim() === String(sshPort);

export const captureFileName = (name: string, atMs: number): string => configFileName(name, Math.floor(atMs / 1000)).replace(/\.txt$/, ".pcapng");

export type Outcome = "allow" | "deny" | "matched" | "no_rule" | "unclear" | "unfinished";

/** What the answer means; the backup says what a FortiGate leaves open. */
export function outcomeOfQuery(result: { state: string; answer: PolicyAnswer | null; stored: StoredRule | null }): Outcome {
  if (result.state !== "done" || !result.answer) return "unfinished";
  const { verdict } = result.answer;
  // A rule that is switched off cannot match, so the backup is out of date.
  if (verdict !== "matched" || !result.stored || result.stored.disabled) return verdict;
  if (result.stored.action === "accept") return "allow";
  return result.stored.action === "deny" ? "deny" : verdict;
}

/** The answer in one text, for a ticket. */
export const queryReport = (host: string, command: string, sentence: string, result: QueryResult): string => [`${host}: ${sentence}`, "", command, result.text.trim()].join("\n").trim();
