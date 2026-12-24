// SSH session logs in the UI. Plain logic, also run by `npm --prefix ui test`.
import type { TreeNode } from "./api";

/** A log file; `host` as in the file name, `started` in local time. */
export interface LogFile {
  /** Path in the log folder: in the folder of its device or, up to 0.3.0, without one. */
  name: string;
  host: string;
  started: string;
  size: number;
  /** Name of the connection when the log was written. */
  device: string | null;
  /** Which file of a long session, from 1. */
  part: number;
  /** Started by itself: old ones are deleted, see Settings. */
  auto: boolean;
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

/** The logs that started by themselves, and how many of them the limits delete. */
export interface LogUsage {
  files: number;
  bytes: number;
  oldFiles: number;
  oldBytes: number;
}

/** The logs of one device. */
export interface DeviceLogs {
  /** Name and address, see `logLabel`; the address alone if it is not known which connection there it was. */
  key: string;
  address: string;
  /** Names of the connections. */
  names: string[];
  files: LogFile[];
}

export type LogNode = Pick<TreeNode, "name" | "host" | "isFolder" | "protocol">;

/** Whose logs to show; without a name for a quick connection. */
export interface LogOwner {
  host: string;
  name?: string;
}

/** Address as it is written in the name of a log (`sanitize_host` in log_name.rs). */
export function logHost(host: string): string {
  const safe = Array.from(host.trim(), (c) => (/^[A-Za-z0-9._-]$/.test(c) ? c : "_"));
  return safe.slice(0, 64).join("") || "host";
}

/** Name as it is written in the name of a log (`clean_name` in log_name.rs). */
function cleanName(name: string): string {
  const utf8 = new TextEncoder();
  let clean = "";
  let bytes = 0;
  for (const c of name.trim()) {
    const kept = /^[\p{Alphabetic}\p{N} ._\-+()[\]&#,'=@]$/u.test(c) ? c : "_";
    bytes += utf8.encode(kept).length;
    if (bytes > 64) break;
    clean += kept;
  }
  return clean.trimEnd();
}

/** How the logs of a device are called (`label` in log_name.rs). */
export function logLabel(name: string | undefined, host: string): string {
  const address = logHost(host);
  const clean = cleanName(name ?? "");
  return clean && clean !== address ? `${clean} (${address})` : address;
}

/** Which connection a log belongs to: the names and the key of its group. */
function finder(nodes: LogNode[]): (log: Pick<LogFile, "host" | "device">) => { key: string; names: string[] } {
  const known = new Map<string, string[]>();
  /** Labels of the connections with an address; a serial port says nothing about the device on it. */
  const at = new Map<string, Set<string>>();
  /** Up to 0.3.0 the logs of a serial port were called "COM3_name". */
  const oldSerial = new Map<string, string>();
  for (const { isFolder, name, host, protocol } of nodes) {
    if (isFolder || !host || !["ssh", "sftp", "serial"].includes(protocol)) continue;
    const label = logLabel(name, host);
    known.set(label, [...new Set(known.get(label)).add(name)]);
    if (protocol === "serial") oldSerial.set(logHost(`${host} ${name}`), label);
    else at.set(logHost(host), (at.get(logHost(host)) ?? new Set()).add(label));
  }
  return ({ host, device }) => {
    const label = device ? logLabel(device, host) : (oldSerial.get(host) ?? host);
    if (known.has(label)) return { key: label, names: known.get(label)! };
    const there = [...(at.get(host) ?? [])];
    // The only one there has been renamed, or was opened by its address.
    if (there.length === 1) return { key: there[0]!, names: known.get(there[0]!)! };
    if (device) return { key: label, names: [device] };
    return { key: host, names: there.flatMap((other) => known.get(other)!).sort((a, b) => a.localeCompare(b)) };
  };
}

/** Logs by device in the order they come in: newest first. */
export function groupLogs(files: LogFile[], nodes: LogNode[]): DeviceLogs[] {
  const find = finder(nodes);
  const groups = new Map<string, DeviceLogs>();
  for (const file of files) {
    const { key, names } = find(file);
    const group = groups.get(key) ?? { key, address: file.host, names, files: [] };
    // Up to 0.3.0 that of a serial port was mixed with the name.
    if (file.device) group.address = file.host;
    group.files.push(file);
    groups.set(key, group);
  }
  return [...groups.values()];
}

/** Key of the group with the logs of `owner`, or of those from its address if there are none under its name. */
export function ownerGroup(owner: LogOwner, nodes: LogNode[], groups: DeviceLogs[]): string {
  const host = logHost(owner.host);
  const { key } = finder(nodes)({ host, device: cleanName(owner.name ?? "") || null });
  return groups.some((g) => g.key === key) || !groups.some((g) => g.key === host) ? key : host;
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
  const last = (path: string) => path.split(/[\\/]/).at(-1);
  return paths.some((path) => last(path) === last(file.name));
}
