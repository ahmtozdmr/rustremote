// A run over confirmed switches and firewalls. Like the command on several
// hosts it goes on while its window is closed.
import { useSyncExternalStore } from "react";
import { api, errorText } from "./api";

export interface DeviceRow<Report> {
  id: string;
  name: string;
  host: string;
  state: "waiting" | "running" | "finished";
  report: Report | null;
}

export interface DeviceRun<Report, Info> {
  /** What the run is for. */
  info: Info;
  rows: DeviceRow<Report>[];
  running: boolean;
  stopping: boolean;
  error: string | null;
}

type RunEvent<Report> = { type: "started"; id: string } | { type: "finished"; id: string; result: Report };

/** `skipped` is the report of a device that was never reached; `stop` ends a run of this kind. */
export function deviceRunStore<Report, Info>(skipped: Report, stop: () => Promise<void> = api.bulkRunStop) {
  type Run = DeviceRun<Report, Info>;
  let run: Run | null = null;
  const listeners = new Set<() => void>();

  function set(next: Run | null) {
    run = next;
    for (const listener of listeners) listener();
  }

  return {
    use: (): Run | null =>
      useSyncExternalStore(
        (listener) => {
          listeners.add(listener);
          return () => listeners.delete(listener);
        },
        () => run,
      ),

    running: (): boolean => !!run?.running,

    /** Start with the devices the person has confirmed; `call` ends with the run and may say more about it. */
    async start(info: Info, devices: { id: string; host: string }[], names: ReadonlyMap<string, string>, call: (onEvent: (event: RunEvent<Report>) => void) => Promise<Partial<Info> | void>) {
      if (run?.running) return;
      set({ info, rows: devices.map(({ id, host }) => ({ id, host, name: names.get(id) ?? host, state: "waiting", report: null })), running: true, stopping: false, error: null });
      // Many answers in a moment become a few redraws.
      let news = new Map<string, Partial<DeviceRow<Report>>>();
      let timer = 0;
      const show = () => {
        window.clearTimeout(timer);
        timer = 0;
        const now = news;
        news = new Map();
        if (run && now.size > 0) set({ ...run, rows: run.rows.map((row) => ({ ...row, ...now.get(row.id) })) });
      };
      let error: string | null = null;
      let more: Partial<Info> | void = undefined;
      try {
        more = await call((event) => {
          news.set(event.id, event.type === "started" ? { state: "running" } : { state: "finished", report: event.result });
          if (!timer) timer = window.setTimeout(show, 100);
        });
      } catch (err) {
        error = errorText(err);
      }
      show();
      if (!run) return;
      // Whoever has no answer after an error was never reached.
      const rows = run.rows.map((row): DeviceRow<Report> => (error && !row.report ? { ...row, state: "finished", report: skipped } : row));
      set({ info: { ...run.info, ...more }, rows, running: false, stopping: false, error });
    },

    stop() {
      if (!run?.running) return;
      set({ ...run, stopping: true });
      void stop().catch(() => undefined);
    },

    clear() {
      if (!run?.running) set(null);
    },
  };
}
