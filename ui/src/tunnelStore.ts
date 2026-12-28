// Saved and open tunnels. Outside their window, so they stay open while that is closed.
import { useSyncExternalStore } from "react";
import { api, isAppError, missingLogin, type AppError, type LoginQuestion, type MissingLogin, type Tunnel, type TunnelProblem, type TypedLogin } from "./api";

/** What has to be answered before a tunnel opens. */
export type TunnelAsk = { kind: "question"; question: LoginQuestion } | { kind: "login"; missing: MissingLogin } | { kind: "identity"; error: AppError };

export interface LiveTunnel {
  /** `lost`: the SSH connection ended by itself. */
  state: "opening" | "open" | "lost" | "failed";
  connections: number;
  bytes: number;
  problem: TunnelProblem | null;
  ask: TunnelAsk | null;
  /** Why it did not open. */
  error: unknown;
}

export interface Tunnels {
  /** Null until read from the vault. */
  saved: Tunnel[] | null;
  /** By id; a tunnel that is closed has no entry. */
  live: Readonly<Record<string, LiveTunnel>>;
}

const EMPTY: Tunnels = { saved: null, live: {} };
const FRESH: LiveTunnel = { state: "opening", connections: 0, bytes: 0, problem: null, ask: null, error: null };

let now = EMPTY;
/** Events and answers from before a lock belong to nobody. */
let turn = 0;
/** Logins typed for one connection, until it is open: a new host key may be asked about in between. */
const typed = new Map<string, TypedLogin>();
const listeners = new Set<() => void>();

function set(next: Tunnels) {
  now = next;
  for (const listener of listeners) listener();
}

function change(id: string, part: Partial<LiveTunnel>) {
  const old = now.live[id];
  if (old) set({ ...now, live: { ...now.live, [id]: { ...old, ...part } } });
}

function drop(...ids: string[]) {
  const live = { ...now.live };
  for (const id of ids) {
    delete live[id];
    typed.delete(id);
  }
  set({ ...now, live });
}

export const useTunnels = (): Tunnels =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => now,
  );

async function keep(list: Promise<Tunnel[]>) {
  const own = turn;
  const saved = await list;
  if (own === turn) set({ ...now, saved });
}

export const loadTunnels = () => keep(api.tunnelList());
export const saveTunnel = (tunnel: Tunnel) => keep(api.tunnelSave(tunnel));
export async function deleteTunnel(id: string) {
  await keep(api.tunnelDelete(id));
  // One that is open goes with its last event.
  const live = now.live[id];
  if (live && (live.state === "lost" || live.state === "failed" || (live.ask && live.ask.kind !== "question"))) drop(id);
}

/** Also the next try after an answer; `login` is what was typed. */
export async function openTunnel(id: string, login?: TypedLogin | null) {
  const old = now.live[id];
  if (old && (old.state === "open" || (old.state === "opening" && !old.ask))) return;
  if (login) typed.set(id, login);
  const own = turn;
  let closed = false;
  set({ ...now, live: { ...now.live, [id]: FRESH } });
  try {
    await api.tunnelOpen(id, typed.get(id) ?? null, (event) => {
      if (own !== turn) return;
      if (event.type === "loginQuestion") change(id, { ask: { kind: "question", question: event } });
      else if (event.type === "state") change(id, { state: "open", ask: null, connections: event.connections, bytes: event.bytes, problem: event.problem });
      else {
        closed = true;
        if (event.lost) change(id, { state: "lost", connections: 0, problem: null });
        else drop(id);
      }
    });
    if (own !== turn) return;
    typed.delete(id);
    // Its events can come before this answer.
    if (!closed) change(id, { state: "open", ask: null });
  } catch (err) {
    if (own !== turn) return;
    const missing = missingLogin(err);
    if (isAppError(err) && (err.code === "cancelled" || err.code === "login_cancelled")) drop(id);
    else if (missing) change(id, { ask: { kind: "login", missing } });
    else if (isAppError(err) && (err.code === "host_key_unknown" || err.code === "host_key_changed")) change(id, { ask: { kind: "identity", error: err } });
    else {
      typed.delete(id);
      change(id, { state: "failed", ask: null, error: err });
    }
  }
}

export function answerTunnel(id: string, answers: string[] | null) {
  const ask = now.live[id]?.ask;
  if (ask?.kind !== "question") return;
  change(id, { ask: null });
  // Too late: the login has ended and says so itself.
  void api.terminalAnswer(ask.question.id, answers).catch(() => undefined);
}

export function closeTunnel(id: string) {
  const live = now.live[id];
  if (!live) return;
  // Nothing runs while the program waits for these answers.
  if (live.state === "lost" || live.state === "failed" || (live.ask && live.ask.kind !== "question")) return drop(id);
  void api.tunnelClose(id).catch(() => undefined);
}

/** The window is closed: open questions are answered with no, and what has ended was seen. */
export function leaveTunnels() {
  for (const [id, live] of Object.entries(now.live)) if (live.ask || live.state === "lost" || live.state === "failed") closeTunnel(id);
}

/** The vault is locked, which closes them. */
export function forgetTunnels() {
  turn++;
  typed.clear();
  set(EMPTY);
}

/** Tunnels that somebody is connected to. */
export const tunnelsInUse = (): number => Object.values(now.live).filter((live) => live.connections > 0).length;

let moved = 0;
/** Whether data went through a tunnel since the last call. */
export function tunnelsMoved(): boolean {
  const before = moved;
  moved = Object.values(now.live).reduce((sum, live) => sum + (live.state === "open" ? live.bytes : 0), 0);
  return moved > before;
}
