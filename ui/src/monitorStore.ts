// The running live monitoring. Outside its window, so it goes on while that
// window is closed or the vault is locked. Rust keeps the pace: timers of a
// minimized window almost stand still.
import { useSyncExternalStore } from "react";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { api, errorText, type MonitorPacket, type MonitorSample } from "./api";
import { t } from "./i18n";
import { addSample, durationText, newRow, pauseRow, resumeRow, USUAL_PACKET, type MonitorRow, type MonitorTarget } from "./monitor";

export interface Monitor {
  rows: MonitorRow[];
  running: boolean;
  everySecs: number;
  packet: MonitorPacket;
  startedAt: number;
  /** End of the monitoring; null while it runs. */
  stoppedAt: number | null;
  error: string | null;
}

export interface Alerts {
  up: boolean;
  down: boolean;
  sound: boolean;
}

/** Redraws at most this often. */
const DRAW_MS = 250;
/** News of this time are told together. */
const TOGETHER_MS = 3000;

let monitor: Monitor | null = null;
/** Newer than `monitor.rows` until the next redraw. */
let rows = new Map<string, MonitorRow>();
let drawTimer = 0;
let alerts: Alerts = { up: true, down: false, sound: true };
let everySecs = 2;
let packet = USUAL_PACKET;
/** Answers to a packet that is no longer sent do not count. */
let packetTurn = 0;
const listeners = new Set<() => void>();
let onNews: ((text: string) => void) | null = null;
let news: { change: "up" | "down"; at: number; names: string[] } | null = null;

function publish() {
  for (const listener of listeners) listener();
}
function set(next: Monitor | null) {
  monitor = next;
  publish();
}
function draw() {
  window.clearTimeout(drawTimer);
  drawTimer = 0;
  if (monitor) set({ ...monitor, rows: [...rows.values()] });
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};
export const useMonitor = (): Monitor | null => useSyncExternalStore(subscribe, () => monitor);
export const useAlerts = (): Alerts => useSyncExternalStore(subscribe, () => alerts);
/** Outages are noted that nothing else keeps. */
export const monitorRecord = (): boolean => !!monitor?.rows.some((row) => row.outages.some((outage) => outage.from !== row.since));
export const monitorNow = (): Monitor | null => monitor;

export function setAlerts(patch: Partial<Alerts>) {
  alerts = { ...alerts, ...patch };
  publish();
}

/** Told in the main window when a host goes down or comes back, if that is wanted. */
export function onMonitorNews(listener: ((text: string) => void) | null) {
  onNews = listener;
}

/** Two short tones: rising = back, falling = gone. */
function beep(change: "up" | "down") {
  try {
    const ctx = new AudioContext();
    const tones = change === "up" ? [660, 880] : [660, 440];
    tones.forEach((hz, i) => {
      const [tone, volume] = [ctx.createOscillator(), ctx.createGain()];
      const at = ctx.currentTime + 0.05 + i * 0.18;
      tone.frequency.value = hz;
      volume.gain.setValueAtTime(0, at);
      volume.gain.linearRampToValueAtTime(0.12, at + 0.02);
      volume.gain.linearRampToValueAtTime(0, at + 0.16);
      tone.connect(volume).connect(ctx.destination);
      tone.start(at);
      tone.stop(at + 0.17);
      if (i > 0) tone.onended = () => void ctx.close();
    });
  } catch {
    // No sound device.
  }
}

function tell(change: "up" | "down", row: MonitorRow) {
  if (!alerts[change]) return;
  const now = Date.now();
  const outage = row.outages.at(-1);
  if (news?.change === change && now - news.at < TOGETHER_MS) {
    news.names.push(row.target.name);
    onNews?.(t(change === "up" ? "monitor.news_up_many" : "monitor.news_down_many", { n: news.names.length, names: news.names.slice(0, 8).join(", ") + (news.names.length > 8 ? "…" : "") }));
    return;
  }
  news = { change, at: now, names: [row.target.name] };
  const ms = outage?.to ? outage.to - outage.from : 0;
  onNews?.(change === "up" ? t("monitor.news_up", { name: row.target.name, duration: durationText(ms, t) }) : t("monitor.news_down", { name: row.target.name }));
  if (alerts.sound) beep(change);
  getCurrentWindow().requestUserAttention(UserAttentionType.Informational).catch(() => undefined);
}

function receive(sample: MonitorSample) {
  const row = rows.get(sample.id);
  // A late answer after stopping, or of a host that was paused or taken out.
  if (!monitor?.running || !row || row.paused) return;
  const { row: next, change } = addSample(row, sample);
  rows.set(sample.id, next);
  // A host that was silent from the start did not "go down".
  if (change && !(change === "down" && next.outages.at(-1)?.from === next.since)) tell(change, next);
  if (!drawTimer) drawTimer = window.setTimeout(draw, DRAW_MS);
}

/** `resumed`: they were in the list before, and pause again if it fails. */
async function ask(targets: MonitorTarget[], resumed = false) {
  if (targets.length === 0) return;
  const turn = packetTurn;
  try {
    const hosts = targets.map(({ id, protocol, host, port }) => ({ id, protocol, host, port }));
    await api.monitorStart(hosts, everySecs, packet, (sample) => turn === packetTurn && receive(sample));
    if (monitor) set({ ...monitor, error: null });
  } catch (err) {
    if (resumed) for (const { id } of targets) if (rows.has(id)) rows.set(id, pauseRow(rows.get(id)!, Date.now()));
    const rest = new Set(resumed ? [] : targets.filter((target) => rows.get(target.id)?.asked === 0).map((target) => target.id));
    rows = new Map([...rows].filter(([id]) => !rest.has(id)));
    if (monitor) set({ ...monitor, rows: [...rows.values()], running: monitor.running && rows.size > 0, error: errorText(err) });
  }
}

const active = () => [...rows.values()].filter((row) => !row.paused).map((row) => row.target);

/** Watch these hosts, together with those that are watched already. One in pause goes on. */
export function startMonitor(targets: MonitorTarget[]) {
  // An ended list that starts again keeps its pauses.
  const paused = new Set(monitor?.running ? [] : monitor?.rows.filter((row) => row.paused).map((row) => row.target.id));
  if (!monitor?.running) {
    rows = new Map();
    monitor = { rows: [], running: true, everySecs, packet, startedAt: Date.now(), stoppedAt: null, error: null };
  }
  const added = targets.filter((target) => !rows.has(target.id));
  for (const target of added) rows.set(target.id, { ...newRow(target), paused: paused.has(target.id) });
  const again = targets.filter((target) => !added.includes(target)).map((target) => target.id);
  draw();
  void ask(added.filter((target) => !paused.has(target.id)));
  resumeMonitor(again);
}

/** Leave these hosts in the list without asking them. */
export function pauseMonitor(ids: string[]) {
  if (!monitor?.running) return;
  const now = Date.now();
  const hosts = ids.filter((id) => rows.get(id)?.paused === false);
  for (const id of hosts) rows.set(id, pauseRow(rows.get(id)!, now));
  if (hosts.length === 0) return;
  void api.monitorStop(hosts).catch(() => undefined);
  draw();
}

export function resumeMonitor(ids: string[]) {
  if (!monitor?.running) return;
  const hosts = ids.flatMap((id) => rows.get(id) ?? []).filter((row) => row.paused);
  for (const row of hosts) rows.set(row.target.id, resumeRow(row));
  if (hosts.length === 0) return;
  draw();
  void ask(hosts.map((row) => row.target), true);
}

export function setMonitorPace(secs: number) {
  everySecs = secs;
  if (!monitor) return;
  set({ ...monitor, everySecs: secs });
  if (monitor.running) void ask(active());
}

/** Ping with another packet. The figures start again: those of two sizes do not add up. */
export function setMonitorPacket(next: MonitorPacket) {
  if (!monitor?.running) return;
  packet = next;
  packetTurn++;
  rows = new Map([...rows].map(([id, row]) => [id, { ...newRow(row.target), paused: row.paused }]));
  set({ ...monitor, packet, rows: [...rows.values()], startedAt: Date.now() });
  void ask(active());
}

/** Start an ended monitoring again, with the same hosts and packet. */
export function restartMonitor() {
  if (monitor && !monitor.running) startMonitor(monitor.rows.map((row) => row.target));
}

export function dropFromMonitor(ids: string[]) {
  for (const id of ids) rows.delete(id);
  void api.monitorStop(ids).catch(() => undefined);
  if (rows.size === 0) return clearMonitor();
  draw();
}

export function stopMonitor() {
  if (!monitor?.running) return;
  void api.monitorStop(null).catch(() => undefined);
  draw();
  set({ ...monitor, running: false, stoppedAt: Date.now() });
}

export function clearMonitor() {
  void api.monitorStop(null).catch(() => undefined);
  rows = new Map();
  // A forgotten large packet would make the next hosts look dead.
  packet = USUAL_PACKET;
  set(null);
}
