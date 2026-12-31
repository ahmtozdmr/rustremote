// Live monitoring: what the answers of a host add up to.
// Plain logic, also run by `npm --prefix ui test`.
import { brokenIp } from "./address.ts";
import type { MonitorPacket, MonitorSample, Protocol } from "./api";

export interface MonitorTarget {
  id: string;
  name: string;
  protocol: Protocol;
  host: string;
  /** Null = the protocol's default port. */
  port: number | null;
}

/** Time without an answer; it starts with the first question that got none. */
export interface Outage {
  from: number;
  /** Null while it lasts. */
  to: number | null;
  /** Pausing the host ended it, not an answer. */
  cut?: true;
}

export interface MonitorRow {
  target: MonitorTarget;
  /** Stays in the list, but is not asked. */
  paused: boolean;
  /** Time of the first question. */
  since: number | null;
  /** The latest question and its answer. */
  last: MonitorSample | null;
  asked: number;
  lost: number;
  /** Sum and number of the measured times. */
  sum: number;
  timed: number;
  max: number;
  /** Questions without an answer since the last answer. */
  silent: number;
  silentFrom: number;
  down: boolean;
  outages: Outage[];
  /** The latest answers for the small chart; null = none came. */
  strip: (number | null)[];
}

/** One lost packet is no outage. Ports are asked less often, so two are enough there. */
export const DOWN_AFTER = { ping: 3, port: 2 };
export const STRIP_LENGTH = 40;
/** The oldest outages of a line that keeps failing are dropped. */
const MAX_OUTAGES = 500;
export const EVERY_SECS = [1, 2, 5, 10, 30];

/** What `ping` of Windows sends. */
export const USUAL_PACKET: MonitorPacket = { size: 32, dontFragment: false };
export const MAX_PING_SIZE = 65500;
/** Suggestions: usual, a VPN, Ethernet (1500) and jumbo frames (9000). */
export const PING_SIZES = [32, 1372, 1472, 8972];
/** Headers of IP and ICMP. */
export const PING_HEADERS = 28;
export const isUsual = (packet: MonitorPacket): boolean => packet.size === USUAL_PACKET.size && !packet.dontFragment;

/** A typed size, or null. */
export function pingSize(text: string): number | null {
  const size = /^\s*\d{1,5}\s*$/.test(text) ? Number(text) : NaN;
  return size <= MAX_PING_SIZE ? size : null;
}

export const newRow = (target: MonitorTarget): MonitorRow => ({
  target,
  paused: false,
  since: null,
  last: null,
  asked: 0,
  lost: 0,
  sum: 0,
  timed: 0,
  max: 0,
  silent: 0,
  silentFrom: 0,
  down: false,
  outages: [],
  strip: [],
});

export type Change = "down" | "up" | null;

/** Add an answer; `change` says whether the host went down or came back with it. */
export function addSample(row: MonitorRow, sample: MonitorSample): { row: MonitorRow; change: Change } {
  const next: MonitorRow = {
    ...row,
    since: row.since ?? sample.at,
    last: sample,
    asked: row.asked + 1,
    strip: [...row.strip.slice(1 - STRIP_LENGTH), sample.ok ? (sample.ms ?? 0) : null],
  };
  if (sample.ok) {
    if (sample.ms !== null) {
      next.sum += sample.ms;
      next.timed += 1;
      next.max = Math.max(next.max, sample.ms);
    }
    next.silent = 0;
    if (!row.down) return { row: next, change: null };
    next.down = false;
    next.outages = row.outages.map((o) => (o.to === null ? { ...o, to: sample.at } : o));
    return { row: next, change: "up" };
  }
  next.lost += 1;
  next.silent += 1;
  if (row.silent === 0) next.silentFrom = sample.at;
  if (row.down || next.silent < DOWN_AFTER[sample.by]) return { row: next, change: null };
  next.down = true;
  next.outages = [...row.outages.slice(1 - MAX_OUTAGES), { from: next.silentFrom, to: null }];
  return { row: next, change: "down" };
}

/** Stop asking a host. The time until it goes on is neither an outage nor a loss. */
export const pauseRow = (row: MonitorRow, at: number): MonitorRow => ({
  ...row,
  paused: true,
  down: false,
  outages: row.outages.map((o) => (o.to === null ? { ...o, to: at, cut: true } : o)),
});

/** Ask it again; what it answered before the pause says nothing about now. */
export const resumeRow = (row: MonitorRow): MonitorRow => ({ ...row, paused: false, last: null, silent: 0 });

export type RowState = "waiting" | "up" | "shaky" | "down" | "paused";

/** `shaky`: the last questions got no answer, which is not an outage yet. */
export function rowState(row: MonitorRow): RowState {
  if (row.paused) return "paused";
  if (row.down) return "down";
  if (!row.last) return "waiting";
  if (row.silent === 0) return "up";
  // Never answered so far: nothing is known.
  return row.lost === row.asked ? "waiting" : "shaky";
}

export const average = (row: MonitorRow): number | null => (row.timed > 0 ? row.sum / row.timed : null);
export const lossPercent = (row: MonitorRow): number => (row.asked > 0 ? (100 * row.lost) / row.asked : 0);
export const downTime = (row: MonitorRow, now: number): number => row.outages.reduce((sum, o) => sum + ((o.to ?? now) - o.from), 0);

/** `total` leaves out the hosts in pause. */
export function sumUp(rows: MonitorRow[]): { total: number; up: number; down: number; paused: number } {
  const states = rows.map(rowState);
  const paused = states.filter((s) => s === "paused").length;
  return { paused, total: rows.length - paused, up: states.filter((s) => s === "up" || s === "shaky").length, down: states.filter((s) => s === "down").length };
}

/** Everything is silent although something answered before: probably this computer's own line. */
export function allGone(rows: MonitorRow[]): boolean {
  const asked = rows.filter((r) => !r.paused);
  return asked.length >= 3 && asked.every((r) => r.down) && asked.some((r) => r.lost < r.asked);
}

export interface LogEntry {
  id: string;
  name: string;
  at: number;
  /** `cut`: paused while it did not answer. */
  kind: "down" | "up" | "cut";
  /** Length of the outage that ended. */
  ms: number | null;
  /** It has not answered since the monitoring began. */
  fromStart: boolean;
}

/** Outages of all hosts as single events, the newest first. */
export function eventLog(rows: MonitorRow[]): LogEntry[] {
  return rows
    .flatMap(({ target, outages, since }) =>
      outages.flatMap((o): LogEntry[] => {
        const down: LogEntry = { id: target.id, name: target.name, at: o.from, kind: "down", ms: null, fromStart: o.from === since };
        return o.to === null ? [down] : [down, { ...down, at: o.to, kind: o.cut ? "cut" : "up", ms: o.to - o.from }];
      }),
    )
    .sort((a, b) => b.at - a.at);
}

type Translate = (key: string, vars?: Record<string, string | number>) => string;

export function durationText(ms: number, t: Translate): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const [h, m] = [Math.floor(s / 3600), Math.floor(s / 60) % 60];
  if (h > 0) return t("monitor.dur_h", { h, m });
  if (m > 0 && s % 60 === 0) return t("monitor.dur_min", { m });
  return m > 0 ? t("monitor.dur_m", { m, s: s % 60 }) : t("monitor.dur_s", { s });
}

export const lossText = (row: MonitorRow): string => {
  const loss = lossPercent(row);
  return loss > 0 && loss < 1 ? "<1" : String(Math.round(loss));
};

/** A short text for the maintenance record. */
export function reportText(rows: MonitorRow[], from: number, to: number, everySecs: number, packet: MonitorPacket, t: Translate, lang: string): string {
  const day = (at: number) => new Date(at).toLocaleDateString(lang, { day: "2-digit", month: "2-digit", year: "numeric" });
  const time = (at: number) => (day(at) === day(from) ? "" : `${day(at)} `) + new Date(at).toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const { total, up, paused } = sumUp(rows);
  const lines = [
    t("monitor.report_title", { day: day(from), from: time(from), to: time(to), duration: durationText(to - from, t) }),
    t("monitor.report_hosts", { n: total + paused, up, every: everySecs }),
    ...(isUsual(packet) ? [] : [t(packet.dontFragment ? "monitor.report_packet_df" : "monitor.report_packet", { size: packet.size })]),
    ...(paused === 0 ? [] : [t("monitor.report_paused", { names: rows.filter((r) => r.paused).map((r) => r.target.name).join(", ") })]),
  ];
  const broken = rows.filter((r) => r.outages.length > 0);
  for (const row of broken) {
    const { name, host } = row.target;
    lines.push("", t("monitor.report_host", { name: name === host ? name : `${name} (${host})`, n: row.outages.length, total: durationText(downTime(row, to), t), loss: lossText(row) }));
    for (const o of row.outages) {
      const start = o.from === row.since ? t("monitor.report_start", { time: time(o.from) }) : time(o.from);
      lines.push(`  ${start} – ${o.to === null ? t("monitor.report_open") : time(o.to)} (${durationText((o.to ?? to) - o.from, t)}${o.cut ? `, ${t("monitor.report_cut")}` : ""})`);
    }
  }
  const fine = rows.filter((r) => r.outages.length === 0 && r.lost < r.asked);
  if (fine.length > 0) {
    const names = fine.map((r) => (r.lost > 0 ? t("monitor.report_loss", { name: r.target.name, loss: lossText(r) }) : r.target.name));
    lines.push("", t("monitor.report_fine", { names: names.join(", ") }));
  }
  return lines.join("\n");
}

/** `10.1.1.5`, `server.local`, `10.1.1.5:8443` or a pasted URL; null = no address. */
function parseAddress(text: string): MonitorTarget | null {
  const bare = text.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/[/?#].*$/, "").replace(/^[^@]*@/, "");
  const match = /^\[([0-9a-f:.]+)\](?::(\d{1,5}))?$/i.exec(bare) ?? /^([0-9a-f]*:[0-9a-f]*:[0-9a-f:.]*)()$/i.exec(bare) ?? /^([^:\s]+)(?::(\d{1,5}))?$/.exec(bare);
  const host = match?.[1]?.toLowerCase() ?? "";
  const port = match?.[2] ? Number(match[2]) : null;
  if (port !== null && (port < 1 || port > 65535)) return null;
  if (!host.includes(":")) {
    // Numbers and dots alone are an IPv4 address or a typing mistake.
    if (/^[\d.]+$/.test(host) && !(/^\d{1,3}(\.\d{1,3}){3}$/.test(host) && host.split(".").every((n) => Number(n) < 256))) return null;
    if (host.length > 253 || !/^[\p{L}\p{N}_]([\p{L}\p{N}_.-]*[\p{L}\p{N}_.])?$/u.test(host)) return null;
  }
  const name = port === null ? host : `${host.includes(":") ? `[${host}]` : host}:${port}`;
  return { id: `address ${name}`, name, protocol: "ssh", host, port };
}

/** Typed or pasted addresses that belong to no saved host. Empty if any part is none. */
export function parseAddresses(text: string): MonitorTarget[] {
  const parts = text.split(/[\s,;]+/).filter(Boolean);
  const found = parts.map(parseAddress);
  // "core switch" is the name of one host, not two.
  if (parts.length > 1 && parts.some((part) => !/[.:]/.test(part))) return [];
  if (found.some((target) => !target)) return [];
  return [...new Map(found.map((target) => [target!.id, target!])).values()];
}

/** The typed text is an address and not the beginning of a name. */
export const looksLikeAddress = (text: string): boolean => /[.:]/.test(text) && parseAddresses(text).length > 0;

/** Why a typed IP address cannot be added: `10.8.0.298` is wrong, `10.8.` not finished yet. */
export function addressProblem(text: string): "broken" | "unfinished" | null {
  if (parseAddresses(text).length > 0) return null;
  const bad = text.split(/[\s;]+/).flatMap((part) => (/^\d+(,\d*)+$/.test(part) ? [part] : part.split(","))).filter((part) => brokenIp(part));
  if (bad.length === 0) return null;
  return bad.every((part) => /^\d{1,3}(\.\d{0,3}){1,3}$/.test(part) && part.split(".").every((n) => Number(n) < 256) && !/^\d+(\.\d+){3}$/.test(part)) ? "unfinished" : "broken";
}
