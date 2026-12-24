// One command on several hosts: who gets it, how, and what the results mean.
// Plain logic, also run by `npm --prefix ui test`.
import type { HostResult, RunMode, Tree, TreeNode } from "./api";
import { DEVICE_KINDS, groupFits } from "./commands.ts";
import { deviceKinds } from "./deviceKind.ts";

/** Device types with a command line of their own instead of a shell. */
const CLI_KINDS = [
  ...["huawei", "juniper", "cisco", "fortigate", "paloalto"],
  ...["nexus", "asa", "arubacx", "procurve", "arubawlan", "comware", "arista", "dellos", "extreme", "ruckus", "alcatel"],
];
const CLI_WORDS = DEVICE_KINDS.filter((k) => CLI_KINDS.includes(k.id)).flatMap((k) => k.words);

/** Hosts a command can go to: SSH connections with an address. */
export const canRun = (node: TreeNode): boolean => !node.isFolder && node.protocol === "ssh" && !!node.host?.trim();

/** Whether the name, folders or tags of a host say that it is a switch or firewall. The server is asked too. */
export function looksLikeDevice(tree: Tree, nodes: TreeNode[]): Set<string> {
  const byId = new Map(tree.nodes.map((n) => [n.id, n]));
  const kinds = deviceKinds(tree);
  return new Set(
    nodes
      .filter((node) => {
        const kind = kinds.get(node.id);
        if (kind && kind.from !== "name") return CLI_KINDS.includes(kind.id);
        const names = [node.name, node.host ?? "", ...node.tags];
        for (let up = node.parent; up; up = byId.get(up)?.parent ?? null) names.push(byId.get(up)?.name ?? "");
        return groupFits(CLI_WORDS, names.join(" "));
      })
      .map((node) => node.id),
  );
}

/** The second and later entries of one address: the command would run twice there. */
export function repeated(hosts: { id: string; host: string; port: number }[]): Set<string> {
  const seen = new Set<string>();
  const again = new Set<string>();
  for (const { id, host, port } of hosts) {
    const key = `${host.trim().toLowerCase()}:${port}`;
    if (seen.has(key)) again.add(id);
    seen.add(key);
  }
  return again;
}

/**
 * `ok`; `failed` = it ran and reported an error; `unsure` = cut off, may have
 * run or still be running; `none` = it was not sent.
 */
export type Outcome = "ok" | "failed" | "unsure" | "none";

/** What network devices write instead of an exit code. */
const REFUSED = [
  /^\s*%\s*(invalid|incomplete|ambiguous|unknown|unrecognized|error|bad|permission|authorization)/im,
  /^\s*error:\s/im,
  /^\s*(unknown command|syntax error|invalid syntax|command fail\.|command parse error|server error)/im,
];

export function outcomeOf(result: HostResult): Outcome {
  switch (result.state) {
    case "done":
      if (result.code !== null) return result.code === 0 ? "ok" : "failed";
      return result.shell && REFUSED.some((pattern) => pattern.test(result.text)) ? "failed" : "ok";
    case "error":
    case "skipped":
    case "no_prompt":
      return "none";
    default:
      return "unsure";
  }
}

/** Line of the table: the last one of an error tells more than the first. */
export function shortText(result: HostResult, outcome: Outcome): string {
  const lines = result.text.split("\n").filter((line) => line.trim());
  return (outcome === "failed" ? lines.at(-1) : lines[0])?.trim() ?? "";
}

/** Rows with the same output together, the largest group first. */
export function sameOutput<T extends { result: HostResult | null }>(rows: T[]): { text: string; rows: T[] }[] {
  const groups = new Map<string, T[]>();
  for (const row of rows) {
    if (!row.result || outcomeOf(row.result) === "none") continue;
    const text = row.result.text.replace(/[ \t]+$/gm, "").trim();
    const group = groups.get(text);
    if (group) group.push(row);
    else groups.set(text, [row]);
  }
  return [...groups].map(([text, list]) => ({ text, rows: list })).sort((a, b) => b.rows.length - a.rows.length);
}

/** A cell for Excel: text of a server must not become a formula. */
function cell(value: string): string {
  const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",;\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

export function toCsv(rows: string[][]): string {
  return `\ufeff${rows.map((row) => row.map(cell).join(",")).join("\r\n")}\r\n`;
}

/** How a host gets the command: the person's choice, else what the host looks like. */
export function modeFor(chosen: RunMode, device: boolean): RunMode {
  return chosen === "auto" && device ? "shell" : chosen;
}
