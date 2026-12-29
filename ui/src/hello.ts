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

/** Whether Windows Hello asks as soon as the app is started. */
export function asksAtStart(status: VaultStatus, justStarted: boolean): boolean {
  return justStarted && !status.unlocked && !status.changes && status.hello === "ready" && status.helloLevel === "start";
}

/** Whether Windows Hello asks once the person is back at a vault that was locked: see [`returnAfterLock`]. */
export function asksOnReturn(status: VaultStatus, lockedAgain: boolean): boolean {
  return lockedAgain && !status.unlocked && !status.changes && status.hello === "ready";
}

/** Time without the mouse after which its next move means that the person is back. */
export const AWAY_MS = 2000;

/**
 * Tells when somebody comes back to the lock screen. Asking at the moment of locking would
 * open the vault again at once: the camera still sees whoever has just locked it.
 */
export function returnAfterLock(lockedAt: number) {
  let last = lockedAt;
  let at: { x: number; y: number } | null = null;
  const away = (now: number) => now - last >= AWAY_MS;
  return {
    /** The page also reports a move when only what is under the pointer changed. */
    moved(now: number, x: number, y: number): boolean {
      const real = !at || Math.abs(at.x - x) + Math.abs(at.y - y) > 3;
      const first = !at;
      if (!real) return false;
      at = { x, y };
      const back = away(now) && !first;
      // The first report only says where the pointer is.
      if (!first || !away(now)) last = now;
      return back;
    },
    enter: (now: number): boolean => away(now),
  };
}
