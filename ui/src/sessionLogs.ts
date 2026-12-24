// SSH session logs in the UI. Plain logic, also run by `npm --prefix ui test`.
import type { Protocol, TreeNode } from "./api";

/** A log file; `host` as in the file name, `started` in local time. */
export interface LogFile {
  name: string;
  host: string;
  started: string;
  size: number;
}

/** A line with its hits as [start, end) in `text`. */
export interface LogLine {
  number: number;
  text: string;
  hits: [number, number][];
}

export interface LogSearch {
  files: { name: string; lines: LogLine[]; more: boolean }[];
  /** Too many hits: the remaining logs were not searched. */
  truncated: boolean;
  unreadable: string[];
}

export interface HostLogs {
  host: string;
  /** Names of the SSH connections with this address. */
  names: string[];
  files: LogFile[];
}

/** Host as it is written in the name of a log (`sanitize_host` in session_log.rs). */
export function logHost(host: string): string {
  const safe = Array.from(host.trim(), (c) => (/^[A-Za-z0-9._-]$/.test(c) ? c : "_"));
  return safe.slice(0, 64).join("") || "host";
}

/** Name in the log files of a tab. A serial port serves many devices, so the name of the host follows it. */
export function logName(protocol: Protocol, host: string, name?: string): string {
  return logHost(protocol === "serial" && name ? `${host} ${name}` : host);
}

/** Logs by host in the order they come in: newest first. */
export function byHost(files: LogFile[], nodes: Pick<TreeNode, "name" | "host" | "isFolder" | "protocol">[]): HostLogs[] {
  const names = new Map<string, string[]>();
  for (const node of nodes) {
    if (node.isFolder || !node.host || !["ssh", "sftp", "serial"].includes(node.protocol)) continue;
    const host = logName(node.protocol, node.host, node.name);
    names.set(host, [...(names.get(host) ?? []), node.name]);
  }
  const groups = new Map<string, HostLogs>();
  for (const file of files) {
    const group = groups.get(file.host) ?? { host: file.host, names: names.get(file.host) ?? [], files: [] };
    group.files.push(file);
    groups.set(file.host, group);
  }
  return [...groups.values()];
}

/** A line cut into plain and found parts. */
export function segments(text: string, hits: [number, number][]): { text: string; hit: boolean }[] {
  const parts: { text: string; hit: boolean }[] = [];
  let at = 0;
  for (const [start, end] of hits) {
    if (start > at) parts.push({ text: text.slice(at, start), hit: false });
    parts.push({ text: text.slice(start, end), hit: true });
    at = end;
  }
  if (at < text.length) parts.push({ text: text.slice(at), hit: false });
  return parts;
}

/** Line of the next (1) or previous (-1) hit seen from `current`; `lines` ascending. */
export function nextHit(lines: number[], current: number | null, step: 1 | -1): number | null {
  if (step === 1) return lines.find((n) => n > (current ?? 0)) ?? lines[0] ?? null;
  return lines.filter((n) => current !== null && n < current).at(-1) ?? lines.at(-1) ?? null;
}

/** The log is one of the files being written (`paths` of the open tabs). */
export function isRecording(file: LogFile, paths: string[]): boolean {
  return paths.some((path) => path.split(/[\\/]/).at(-1) === file.name);
}
