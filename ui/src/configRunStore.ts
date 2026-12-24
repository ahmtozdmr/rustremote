// The backup of device configurations that is running. Like the command on
// several hosts it goes on while its window is closed.
import { useSyncExternalStore } from "react";
import { api, errorText, type ConfirmedDevice, type DeviceReport } from "./api";

export interface ConfigRow {
  id: string;
  name: string;
  host: string;
  state: "waiting" | "running" | "finished";
  report: DeviceReport | null;
}

export interface ConfigRun {
  rows: ConfigRow[];
  running: boolean;
  stopping: boolean;
  error: string | null;
}

let run: ConfigRun | null = null;
const listeners = new Set<() => void>();

function set(next: ConfigRun | null) {
  run = next;
  for (const listener of listeners) listener();
}

export function useConfigRun(): ConfigRun | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => run,
  );
}

export const configRunning = (): boolean => !!run?.running;

const SKIPPED: DeviceReport = { state: "skipped", version: null, before: null, added: 0, removed: 0, cut: false, answer: null, error: null, ms: 0 };

/** Start with the devices the person has confirmed. */
export async function startConfigRun(devices: ConfirmedDevice[], names: ReadonlyMap<string, string>, parallel: number) {
  if (run?.running) return;
  set({ rows: devices.map(({ id, host }) => ({ id, host, name: names.get(id) ?? host, state: "waiting", report: null })), running: true, stopping: false, error: null });
  // Many answers in a moment become a few redraws.
  let news = new Map<string, Partial<ConfigRow>>();
  let timer = 0;
  const show = () => {
    window.clearTimeout(timer);
    timer = 0;
    const now = news;
    news = new Map();
    if (run && now.size > 0) set({ ...run, rows: run.rows.map((row) => ({ ...row, ...now.get(row.id) })) });
  };
  let error: string | null = null;
  try {
    await api.configBackupStart(devices, parallel, (event) => {
      news.set(event.id, event.type === "started" ? { state: "running" } : { state: "finished", report: event.result });
      if (!timer) timer = window.setTimeout(show, 100);
    });
  } catch (err) {
    error = errorText(err);
  }
  show();
  if (!run) return;
  // Whoever has no answer after an error was never reached.
  const rows = run.rows.map((row): ConfigRow => (error && !row.report ? { ...row, state: "finished", report: SKIPPED } : row));
  set({ rows, running: false, stopping: false, error });
}

export function stopConfigRun() {
  if (!run?.running) return;
  set({ ...run, stopping: true });
  void api.bulkRunStop().catch(() => undefined);
}

export function clearConfigRun() {
  if (!run?.running) set(null);
}
