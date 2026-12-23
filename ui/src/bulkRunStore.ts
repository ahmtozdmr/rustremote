// The command running on several hosts. Outside the window that shows it, so it
// goes on (and keeps its results) while that window or the vault is closed.
import { useSyncExternalStore } from "react";
import { api, errorText, type ConfirmedHost, type HostResult } from "./api";

export interface RunRow {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  state: "waiting" | "running" | "finished";
  result: HostResult | null;
}

export interface BulkRun {
  rows: RunRow[];
  /** The command as it may be shown: secrets hidden, parameters as typed. */
  shown: string;
  /** To fill the form again; without secrets. */
  template: string;
  values: Record<string, string>;
  /** Marked as risky in the command vault: a retry must ask as strictly. */
  marked: boolean;
  running: boolean;
  stopping: boolean;
  /** Hosts that wait for a second "go" after the first one was tried. */
  held: number;
  error: string | null;
}

export interface RunOptions {
  parallel: number;
  timeoutSecs: number;
  /** Try the first host alone, then ask again. */
  firstOnly: boolean;
}

let run: BulkRun | null = null;
/** Counts the calls to Rust. */
let turns = 0;
/** Confirmed hosts that were not sent yet; the texts may hold secrets. */
let held: { hosts: ConfirmedHost[]; options: RunOptions } | null = null;
const listeners = new Set<() => void>();

function set(next: BulkRun | null) {
  run = next;
  for (const listener of listeners) listener();
}

const SKIPPED: HostResult = { state: "skipped", code: null, text: "", truncated: false, shell: false, question: null, error: null, ms: 0 };

export function useBulkRun(): BulkRun | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => run,
  );
}

export const bulkRunning = (): boolean => !!run?.running;

async function send(hosts: ConfirmedHost[], options: RunOptions) {
  const turn = ++turns;
  // Many answers in a moment become a few redraws.
  let news = new Map<string, Partial<RunRow>>();
  let timer = 0;
  const show = () => {
    window.clearTimeout(timer);
    timer = 0;
    const now = news;
    news = new Map();
    // Late answers of a run that was replaced belong to nobody.
    if (run && turn === turns && now.size > 0) set({ ...run, rows: run.rows.map((row) => ({ ...row, ...now.get(row.id) })) });
  };
  let error: string | null = null;
  try {
    await api.bulkRunStart(hosts, options.parallel, options.timeoutSecs, (event) => {
      news.set(event.id, event.type === "started" ? { state: "running" } : { state: "finished", result: event.result });
      if (!timer) timer = window.setTimeout(show, 100);
    });
  } catch (err) {
    error = errorText(err);
  }
  show();
  if (!run) return;
  // The call is over: whoever has no answer now was never reached.
  const sent = new Set(hosts.map((h) => h.id));
  const rows = run.rows.map((row): RunRow => (sent.has(row.id) && row.state !== "finished" && error ? { ...row, state: "finished", result: SKIPPED } : row));
  const stopped = run.stopping;
  set({ ...run, rows, running: false, stopping: false, error, held: held?.hosts.length ?? 0 });
  if (stopped || error) dropHeld();
}

/** Start on the hosts the person has confirmed. */
export function startBulkRun(hosts: ConfirmedHost[], rows: RunRow[], about: Pick<BulkRun, "shown" | "template" | "values" | "marked">, options: RunOptions) {
  if (run?.running) return;
  const first = options.firstOnly && hosts.length > 1;
  held = first ? { hosts: hosts.slice(1), options } : null;
  set({ ...about, rows, running: true, stopping: false, held: 0, error: null });
  void send(first ? hosts.slice(0, 1) : hosts, options);
}

/** The first host looked good: go on with the others. */
export function continueBulkRun() {
  if (!run || run.running || !held) return;
  const { hosts, options } = held;
  held = null;
  set({ ...run, running: true, held: 0 });
  void send(hosts, options);
}

/** Leave out the hosts that wait for the second "go". */
export function dropHeld() {
  if (!held) return;
  held = null;
  if (run) set({ ...run, held: 0, rows: run.rows.map((row) => (row.state === "waiting" ? { ...row, state: "finished", result: SKIPPED } : row)) });
}

export function stopBulkRun() {
  if (!run?.running) return dropHeld();
  set({ ...run, stopping: true });
  void api.bulkRunStop().catch(() => undefined);
}

export function clearBulkRun() {
  if (run?.running) return;
  held = null;
  set(null);
}
