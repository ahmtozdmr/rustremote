import type { HelloState, VaultStatus } from "./api";

const REASONS: Partial<Record<HelloState, string>> = {
  restarted: "hello.reason.restarted",
  password_due: "hello.reason.password_due",
  failed: "hello.reason.failed",
  broken: "hello.reason.broken",
};

/** Text key saying why the master password is wanted although Windows Hello is on; null = nothing to say. */
export function helloReason(state: HelloState): string | null {
  return REASONS[state] ?? null;
}

/**
 * Whether Windows Hello asks without a click. Only right after the start: a window that
 * comes up by itself later should make people suspicious.
 */
export function asksAtStart(status: VaultStatus, justStarted: boolean): boolean {
  return justStarted && !status.unlocked && !status.changes && status.hello === "ready" && status.helloLevel === "start";
}
