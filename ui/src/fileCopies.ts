// File copies as the status bar shows them, whatever tab is in front.
// Plain logic, also run by `npm --prefix ui test`.
import { idleRate, startRate, updateRate, type Rate } from "./transferRate.ts";

/**
 * `offered`: copied on a server, not read yet. `ready`: on this computer's clipboard.
 * `queued`, `paused` and `lost` (no connection) go on later.
 */
export type CopyState = "running" | "queued" | "paused" | "lost" | "offered" | "ready" | "done" | "failed";

export interface CopyInfo {
  /** The tab it belongs to. */
  tab: string;
  kind: "rdp" | "sftp" | "smb";
  /** File name, or what is copied. */
  label: string;
  /** Which way it goes, as an arrow; empty when the label says it. */
  arrow: "\u2191" | "\u2193" | "";
  files: { done: number; total: number } | null;
  transferred: number;
  total: number | null;
}

export interface Copy extends CopyInfo {
  id: string;
  state: CopyState;
  /** Files of a finished copy that are missing. */
  partial: boolean;
  stopping: boolean;
  rate: Rate;
  startedAt: number;
  endedAt: number | null;
}

/** Copies that are over sooner than this are not shown while they run. */
const SHOW_AFTER_MS = 400;
/** How long a result stays; `offered` and `ready` stay until something else is copied. */
const RESULT_MS = 15_000;

const HOLDS: readonly CopyState[] = ["queued", "paused", "lost"];
const over = (copy: Copy) => copy.state === "done" || copy.state === "failed";

export function createCopies() {
  let list: readonly Copy[] = [];
  const listeners = new Set<() => void>();

  function set(next: readonly Copy[]) {
    list = next;
    for (const listener of listeners) listener();
  }
  const change = (id: string, patch: (copy: Copy) => Copy) => {
    if (list.some((copy) => copy.id === id)) set(list.map((copy) => (copy.id === id ? patch(copy) : copy)));
  };
  const put = (copy: Copy) => set([...list.filter((other) => other.id !== copy.id), copy]);

  return {
    list: () => list,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },

    start(id: string, info: CopyInfo, now: number) {
      put({ ...info, id, state: "running", partial: false, stopping: false, rate: { ...startRate(now), bytes: info.transferred }, startedAt: now, endedAt: null });
    },
    /** News of a running copy, or of the last block of a paused one; one that was forgotten stays forgotten. */
    progress(id: string, info: Partial<CopyInfo>, now: number) {
      change(id, (copy) => (copy.state === "running" || copy.state === "paused" ? { ...copy, ...info, rate: updateRate(copy.rate, info.transferred ?? copy.transferred, now) } : copy));
    },
    /** It waits, or with `running` goes on. */
    hold(id: string, state: "running" | "queued" | "paused" | "lost", now: number) {
      change(id, (copy) => (copy.state === state ? copy : { ...copy, state, rate: { ...startRate(now), bytes: copy.transferred } }));
    },
    stopping: (id: string) => change(id, (copy) => ({ ...copy, stopping: true })),
    end(id: string, state: "ready" | "done" | "failed", now: number, partial = false) {
      change(id, (copy) => ({ ...copy, state, partial, endedAt: now }));
    },
    /** Files that wait on a server: only the latest copy can be pasted. */
    offer(id: string, info: CopyInfo, now: number) {
      set(list.filter((copy) => copy.state !== "offered" && copy.state !== "ready"));
      put({ ...info, id, state: "offered", partial: false, stopping: false, rate: startRate(now), startedAt: now, endedAt: null });
    },
    /** What tab `tab` offered cannot be pasted any more. */
    gone(tab: string) {
      const next = list.filter((copy) => copy.tab !== tab || (copy.state !== "offered" && copy.state !== "ready"));
      if (next.length !== list.length) set(next);
    },
    remove(id: string) {
      if (list.some((copy) => copy.id === id)) set(list.filter((copy) => copy.id !== id));
    },
    /** The connection behind these copies is closed. */
    drop(tab: string, kind: CopyInfo["kind"]) {
      const next = list.filter((copy) => copy.tab !== tab || copy.kind !== kind);
      if (next.length !== list.length) set(next);
    },
    /** Forget old results and the speed of stalled copies. */
    tick(now: number) {
      const next = list
        .filter((copy) => !over(copy) || copy.endedAt === null || now - copy.endedAt < RESULT_MS)
        .map((copy) => {
          const rate = copy.state === "running" ? idleRate(copy.rate, now) : copy.rate;
          return rate === copy.rate ? copy : { ...copy, rate };
        });
      if (next.length !== list.length || next.some((copy, at) => copy !== list[at])) set(next);
    },
  };
}

/** The copy to show: a running one, else one that is held up, else the latest news. `more`: others that have not ended either. */
export function chooseCopy(list: readonly Copy[], now: number): { copy: Copy; more: number } | null {
  const visible = list.filter((copy) => copy.state !== "running" || now - copy.startedAt >= SHOW_AFTER_MS);
  const running = visible.filter((copy) => copy.state === "running");
  const held = visible.filter((copy) => HOLDS.includes(copy.state));
  const first = running.at(-1) ?? held.find((copy) => copy.state !== "queued");
  if (first) return { copy: first, more: running.length + held.length - 1 };
  const since = (copy: Copy) => copy.endedAt ?? copy.startedAt;
  const latest = visible.filter((copy) => copy.state !== "queued").reduce<Copy | null>((best, copy) => (best && since(best) > since(copy) ? best : copy), null);
  return latest && { copy: latest, more: 0 };
}

/** The app's file copies. */
export const copies = createCopies();
