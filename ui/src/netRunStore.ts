// Tables read from switches: the run that is going on and what they said. Only
// in memory; locking the vault forgets it. Goes on while its window is closed.
import { useSyncExternalStore } from "react";
import { api, errorText, type ConfirmedDevice, type NetKind, type NetReport, type NetScope } from "./api";
import type { DeviceRead } from "./netTables";

export interface NetRun {
  scope: NetScope;
  rows: { id: string; name: string; state: "waiting" | "running" | "finished"; report: NetReport | null }[];
  running: boolean;
  stopping: boolean;
  error: string | null;
}

interface NetState {
  run: NetRun | null;
  /** Newest reading of each device to find something. */
  where: ReadonlyMap<string, DeviceRead>;
  /** The same to see its ports. */
  ports: ReadonlyMap<string, DeviceRead>;
}

const EMPTY: NetState = { run: null, where: new Map(), ports: new Map() };
let state = EMPTY;
/** Counts the locks: late answers of before belong to nobody. */
let life = 0;
const listeners = new Set<() => void>();

function set(next: Partial<NetState>) {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

export function useNet(): NetState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
}

export const netRunning = (): boolean => !!state.run?.running;

const KINDS_KEY = "rustremote.net.kinds";
const WHERE_KEY = "rustremote.net.where";

function stored<T>(key: string, empty: T): T {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T | null) ?? empty;
  } catch {
    return empty;
  }
}

/** Kinds that worked or were chosen before, by host id. */
export const rememberedKinds = (): Map<string, NetKind> => new Map(Object.entries(stored<Record<string, NetKind>>(KINDS_KEY, {})));
/** Devices that were asked the last time something was looked for. */
export const lastDevices = (): string[] => stored<string[]>(WHERE_KEY, []);

const SKIPPED: NetReport = { state: "skipped", truncated: false, question: null, error: null, device: null, tables: null, ms: 0 };

/** Read the devices the person has confirmed. */
export async function startNetRun(devices: ConfirmedDevice<NetKind>[], names: ReadonlyMap<string, string>, scope: NetScope, parallel: number) {
  if (state.run?.running) return;
  localStorage.setItem(KINDS_KEY, JSON.stringify({ ...stored(KINDS_KEY, {}), ...Object.fromEntries(devices.map((d) => [d.id, d.kind])) }));
  if (scope === "where") localStorage.setItem(WHERE_KEY, JSON.stringify(devices.map((d) => d.id)));
  const byId = new Map(devices.map((d) => [d.id, d]));
  const nameOf = (id: string) => names.get(id) ?? byId.get(id)?.host ?? id;
  const mine = life;
  set({ run: { scope, rows: devices.map(({ id }) => ({ id, name: nameOf(id), state: "waiting", report: null })), running: true, stopping: false, error: null } });
  // Many answers in a moment become a few redraws.
  let news = new Map<string, NetReport | null>();
  let timer = 0;
  const show = () => {
    window.clearTimeout(timer);
    timer = 0;
    const now = news;
    news = new Map();
    if (mine !== life || !state.run || now.size === 0) return;
    const rows = state.run.rows.map((row) => (now.has(row.id) ? { ...row, state: now.get(row.id) ? ("finished" as const) : ("running" as const), report: now.get(row.id) ?? null } : row));
    const reads = new Map(state[scope]);
    for (const [id, report] of now) {
      const device = byId.get(id);
      if (!report || !device) continue;
      // A device that cannot be reached any more keeps nothing old: it would look current.
      if (report.tables) reads.set(id, { id, name: nameOf(id), host: device.host, kind: device.kind, scope, at: Date.now(), report });
      else reads.delete(id);
    }
    set({ run: { ...state.run, rows }, [scope]: reads });
  };
  let error: string | null = null;
  try {
    await api.netReadStart(devices, scope, parallel, (event) => {
      news.set(event.id, event.type === "started" ? null : event.result);
      if (!timer) timer = window.setTimeout(show, 100);
    });
  } catch (err) {
    error = errorText(err);
  }
  show();
  if (mine !== life || !state.run) return;
  const rows = state.run.rows.map((row) => (row.report ? row : { ...row, state: "finished" as const, report: SKIPPED }));
  set({ run: { ...state.run, rows, running: false, stopping: false, error } });
}

export function stopNetRun() {
  if (!state.run?.running) return;
  set({ run: { ...state.run, stopping: true } });
  void api.bulkRunStop().catch(() => undefined);
}

/** The vault was locked. Rust stops the run itself. */
export function forgetNet() {
  life++;
  set(EMPTY);
}
