// The SFTP transfers of all tabs: they wait for their turn, can be paused, and go
// on by themselves when the connection of their tab is back. Outside the panel, so
// closing it does not matter. Plain logic, also run by `npm --prefix ui test`.
import { copies as appCopies, type createCopies } from "./fileCopies.ts";
import { idleRate, startRate, updateRate, type Rate } from "./transferRate.ts";
import { transfers as appTransfers, type createTransfers } from "./transfers.ts";

/** Transfers of one tab that run at the same time; the others wait. */
const AT_ONCE = 2;
/** Attempts without any progress on a connection that seems to be up. */
const MAX_TRIES = 5;
const RETRY_MS = 4000;
/** How long a result without an error stays in the list. */
const RESULT_MS = 4000;
const IDLE_MS = 2000;

export interface JobProgress {
  transferred: number;
  total: number | null;
  /** Known for several files only. */
  files?: { done: number; total: number };
}

export type Phase = "waiting" | "running" | "lost" | "failed" | "done" | "cancelled";

export interface Outcome {
  bytes: number;
  /** Files that were there already and stay as they are. */
  skipped?: number;
  /** Links to folders that were not followed. */
  links?: number;
}

/** What one attempt gets. */
export interface Attempt {
  /** Name of the transfer in the app. */
  job: string;
  /** Current session of one of its tabs. */
  session(tab: string): string;
  report(progress: JobProgress): void;
  signal: AbortSignal;
  /** Where the files stand that are sent piece by piece, by their path. */
  offsets: Map<string, number>;
}

export interface JobSpec {
  /** Tab in whose panel it is listed. */
  tab: string;
  /** The other tab of a copy between servers. */
  otherTab?: string;
  /** Tab of the server that is written to; null for this computer. */
  writes: string | null;
  /** Folder that is written to. */
  dir: string;
  label: string;
  /** One attempt; it goes on where the one before has stopped. */
  run(attempt: Attempt): Promise<Outcome>;
  /** The person wants another try after a failure. */
  again?(): void;
}

export interface Job {
  id: number;
  tab: string;
  writes: string | null;
  dir: string;
  label: string;
  phase: Phase;
  /** The person holds it back. */
  held: boolean;
  /** A connection is missing. */
  offline: boolean;
  stopping: boolean;
  progress: JobProgress;
  rate: Rate;
  skipped: number;
  links: number;
  error: string | null;
}

export interface Backend {
  pause(job: string, paused: boolean): void;
  /** Forget the transfer and delete what it left; `session` leads to the server written to. */
  end(job: string, session: string | null): Promise<unknown>;
  /** Make SFTP ready on a session. */
  open(session: string): Promise<unknown>;
  /** The connection is gone, or the session with it. */
  isLost(reason: unknown): boolean;
  text(reason: unknown): string;
}

interface Inner {
  spec: JobSpec;
  key: string;
  owners: string[];
  stop: AbortController;
  /** Lets go of its place among the app's transfers. */
  finish: () => void;
  offsets: Map<string, number>;
  /** Sessions of the last attempt. */
  used: string;
  /** Bytes at the last attempt that failed. */
  reached: number;
  tries: number;
}

export type SftpQueue = ReturnType<typeof createQueue>;

export const unfinished = (job: Job) => job.phase === "waiting" || job.phase === "running" || job.phase === "lost";

export function createQueue(copies: ReturnType<typeof createCopies>, transfers: ReturnType<typeof createTransfers>) {
  let backend: Backend | null = null;
  let list: readonly Job[] = [];
  let seq = 0;
  let idle: ReturnType<typeof setInterval> | undefined;
  const inner = new Map<number, Inner>();
  /** Sessions by tab; null while the tab is not connected. */
  let sessions: ReadonlyMap<string, string | null> = new Map();
  const listeners = new Set<() => void>();
  const arrivals = new Set<(job: Job) => void>();

  const shown = (id: number) => `sftp/${id}`;
  const get = (id: number) => list.find((job) => job.id === id);
  function set(next: readonly Job[]) {
    list = next;
    for (const listener of listeners) listener();
  }
  const online = (item: Inner) => item.owners.every((tab) => sessions.get(tab));
  const usedNow = (item: Inner) => item.owners.map((tab) => sessions.get(tab)).join("|");
  function patch(id: number, change: Partial<Job>) {
    const item = inner.get(id);
    set(list.map((job) => (job.id === id ? { ...job, ...change, offline: item ? !online(item) : false } : job)));
    const job = get(id);
    if (!job || !unfinished(job)) return;
    const state = job.held ? "paused" : job.phase === "running" ? "running" : job.phase === "lost" || job.offline ? "lost" : "queued";
    copies.hold(shown(id), state, Date.now());
  }

  /** It will not be tried again by itself. */
  function settle(id: number, change: Partial<Job>) {
    patch(id, change);
    inner.get(id)?.finish();
    const job = get(id);
    if (job) for (const listener of arrivals) listener(job);
    if (job?.phase !== "failed") setTimeout(() => forget(id), RESULT_MS);
    pump();
  }

  /** What it has left unfinished is deleted. */
  function forget(id: number) {
    const item = inner.get(id);
    if (!item) return;
    inner.delete(id);
    void backend?.end(item.key, sessionOf(item)).catch(() => undefined);
    set(list.filter((job) => job.id !== id));
  }
  const sessionOf = (item: Inner) => (item.spec.writes === null ? null : (sessions.get(item.spec.writes) ?? null));

  /** Its place among the app's transfers: closing the tab or the app asks first. */
  function register(id: number, item: Inner) {
    item.stop = new AbortController();
    item.stop.signal.addEventListener("abort", () => stopped(id));
    const ended = new Promise<void>((resolve) => {
      item.finish = resolve;
    });
    const busy = () => {
      const job = get(id);
      return job?.phase === "running" && !job.held;
    };
    void transfers.run(item.owners, "sftp", item.stop, () => ended, busy);
  }

  function stopped(id: number) {
    const job = get(id);
    const item = inner.get(id);
    if (!job || !item) return;
    if (job.phase === "running") {
      // The attempt ends by itself, after it has cleaned up.
      patch(id, { stopping: true });
      copies.stopping(shown(id));
    } else if (unfinished(job)) void cancelled(id, item);
  }

  async function cancelled(id: number, item: Inner) {
    copies.stopping(shown(id));
    patch(id, { stopping: true, phase: "running", held: false });
    await backend?.end(item.key, sessionOf(item)).catch(() => undefined);
    copies.remove(shown(id));
    settle(id, { phase: "cancelled", stopping: false });
  }

  /** Start what may run now. */
  function pump() {
    for (const { id, tab } of list) {
      const job = get(id)!;
      const item = inner.get(id);
      if (job.phase !== "waiting" || job.held || !item || !online(item)) continue;
      const running = list.filter((other) => other.tab === tab && other.phase === "running" && !other.held);
      if (running.length < AT_ONCE) void attempt(id, item);
    }
  }

  async function attempt(id: number, item: Inner) {
    if (!backend) return;
    const back = backend;
    item.used = usedNow(item);
    const current = new Map(item.owners.map((tab) => [tab, sessions.get(tab)!]));
    patch(id, { phase: "running", error: null, rate: { ...startRate(Date.now()), bytes: get(id)!.progress.transferred } });
    watchIdle();
    const { signal } = item.stop;
    try {
      try {
        for (const session of current.values()) await back.open(session);
      } catch (reason) {
        // SFTP has worked on this tab before, so it is the connection.
        if (!signal.aborted) return lost(id, item, reason);
      }
      signal.throwIfAborted();
      const outcome = await item.spec.run({
        job: item.key,
        session: (tab) => current.get(tab)!,
        signal,
        offsets: item.offsets,
        report(progress) {
          const now = Date.now();
          copies.progress(shown(id), { transferred: progress.transferred, total: progress.total, files: progress.files ?? null }, now);
          set(list.map((job) => (job.id === id ? { ...job, progress, rate: updateRate(job.rate, progress.transferred, now) } : job)));
        },
      });
      copies.end(shown(id), "done", Date.now());
      settle(id, { phase: "done", held: false, skipped: outcome.skipped ?? 0, links: outcome.links ?? 0, progress: { transferred: outcome.bytes, total: outcome.bytes } });
    } catch (reason) {
      if (signal.aborted) await cancelled(id, item);
      else if (back.isLost(reason)) lost(id, item, reason);
      else fail(id, reason);
    }
  }

  function fail(id: number, reason: unknown) {
    copies.end(shown(id), "failed", Date.now());
    settle(id, { phase: "failed", held: false, error: backend!.text(reason) });
  }

  function lost(id: number, item: Inner, reason: unknown) {
    const { transferred } = get(id)!.progress;
    item.tries = transferred > item.reached ? 1 : item.tries + 1;
    item.reached = Math.max(item.reached, transferred);
    patch(id, { phase: "lost" });
    if (online(item) && usedNow(item) !== item.used) patch(id, { phase: "waiting" });
    else if (online(item)) {
      // The tab has not noticed yet, or only the SFTP part of the connection broke.
      if (item.tries > MAX_TRIES) return fail(id, reason);
      const { used } = item;
      setTimeout(() => {
        if (inner.get(id) !== item || item.used !== used || get(id)?.phase !== "lost") return;
        if (online(item)) patch(id, { phase: "waiting" });
        pump();
      }, RETRY_MS * item.tries);
    }
    pump();
  }

  /** A stalled transfer sends no news: its old speed must not stay on screen. */
  function watchIdle() {
    clearInterval(idle);
    idle = setInterval(() => {
      if (!list.some((job) => job.phase === "running")) return clearInterval(idle);
      const now = Date.now();
      set(list.map((job) => (job.phase === "running" ? { ...job, rate: idleRate(job.rate, now) } : job)));
    }, IDLE_MS);
  }

  function setHeld(id: number, held: boolean) {
    const job = get(id);
    const item = inner.get(id);
    if (!job || !item || !unfinished(job) || job.stopping || job.held === held) return;
    backend?.pause(item.key, held);
    patch(id, { held, rate: { ...startRate(Date.now()), bytes: job.progress.transferred } });
  }

  return {
    use(next: Backend) {
      backend = next;
    },
    list: () => list,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    /** Called when a transfer has ended, however it did. */
    onEnded(listener: (job: Job) => void) {
      arrivals.add(listener);
      return () => void arrivals.delete(listener);
    },

    add(spec: JobSpec): number {
      const id = ++seq;
      const owners = [...new Set([spec.tab, spec.otherTab ?? spec.tab])];
      const item: Inner = { spec, key: crypto.randomUUID(), owners, stop: new AbortController(), finish: () => undefined, offsets: new Map(), used: "", reached: 0, tries: 0 };
      inner.set(id, item);
      register(id, item);
      const now = Date.now();
      copies.start(shown(id), { tab: spec.tab, kind: "sftp", label: spec.label, arrow: "", files: null, transferred: 0, total: null }, now);
      const { tab, writes, dir, label } = spec;
      set([...list, { id, tab, writes, dir, label, phase: "waiting", held: false, offline: false, stopping: false, progress: { transferred: 0, total: null }, rate: startRate(now), skipped: 0, links: 0, error: null }]);
      patch(id, {});
      pump();
      return id;
    },

    /** Pause transfers or let them go on. */
    hold(ids: number[], held: boolean) {
      for (const id of ids) setHeld(id, held);
      pump();
    },
    cancel: (id: number) => inner.get(id)?.stop.abort(),

    /** Once more after a failure; what has arrived is not sent again. */
    retry(id: number) {
      const item = inner.get(id);
      const job = get(id);
      if (!item || job?.phase !== "failed") return;
      item.spec.again?.();
      item.tries = 0;
      register(id, item);
      copies.start(shown(id), { tab: job.tab, kind: "sftp", label: job.label, arrow: "", files: job.progress.files ?? null, transferred: job.progress.transferred, total: job.progress.total }, Date.now());
      patch(id, { phase: "waiting", error: null });
      pump();
    },

    /** Take a failed transfer off the list. */
    dismiss(id: number) {
      if (get(id)?.phase !== "failed") return;
      copies.remove(shown(id));
      forget(id);
    },

    /** The tabs that are open now, with the session of those that are connected. */
    connected(next: ReadonlyMap<string, string | null>) {
      const same = next.size === sessions.size && [...next].every(([tab, session]) => sessions.has(tab) && sessions.get(tab) === session);
      if (same) return;
      const closed = [...sessions.keys()].filter((tab) => !next.has(tab));
      sessions = next;
      for (const [id, item] of [...inner]) {
        const job = get(id);
        if (!job) continue;
        if (item.owners.some((tab) => closed.includes(tab))) {
          if (unfinished(job)) item.stop.abort();
          else forget(id);
        } else if (job.phase === "lost" && online(item) && usedNow(item) !== item.used) patch(id, { phase: "waiting" });
        else if (unfinished(job)) patch(id, {});
      }
      for (const tab of closed) copies.drop(tab, "sftp");
      pump();
    },
  };
}

/** The app's SFTP transfers. */
export const sftpQueue = createQueue(appCopies, appTransfers);
