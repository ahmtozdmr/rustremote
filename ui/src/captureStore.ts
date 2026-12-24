// The packet capture that is running or waits to be saved. It goes on while its
// window is closed.
import { useSyncExternalStore } from "react";
import { api, errorText, type CaptureRequest, type CaptureResult, type FirewallTarget } from "./api";

export interface CaptureRun {
  name: string;
  command: string;
  startedAt: number;
  /** Asked for. */
  wanted: number;
  seconds: number;
  /** Seen so far. */
  packets: number;
  running: boolean;
  stopping: boolean;
  result: CaptureResult | null;
  error: string | null;
  /** Where the file is. */
  savedTo: string | null;
}

let run: CaptureRun | null = null;
const listeners = new Set<() => void>();

function set(next: CaptureRun | null) {
  run = next;
  for (const listener of listeners) listener();
}

export function useCapture(): CaptureRun | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => run,
  );
}

export const captureRunning = (): boolean => !!run?.running;

export async function startCapture(name: string, firewall: FirewallTarget, request: CaptureRequest, seconds: number, command: string) {
  if (run?.running) return;
  const startedAt = Date.now();
  // Locking the vault forgets the run; its late answers belong to nobody then.
  const mine = () => run?.startedAt === startedAt;
  set({ name, command, startedAt, wanted: request.count, seconds, packets: 0, running: true, stopping: false, result: null, error: null, savedTo: null });
  try {
    const result = await api.captureRun(firewall, request, seconds, command, (packets) => mine() && run?.running && set({ ...run, packets }));
    if (mine()) set({ ...run!, running: false, packets: result.packets, result });
  } catch (err) {
    if (mine()) set({ ...run!, running: false, error: errorText(err) });
  }
}

export function stopCapture() {
  if (!run?.running) return;
  set({ ...run, stopping: true });
  void api.firewallStop().catch(() => undefined);
}

export function captureSaved(path: string) {
  if (run) set({ ...run, savedTo: path });
}

/** Forget the packets, here and in Rust. */
export function clearCapture() {
  if (run?.running) return;
  set(null);
  void api.captureClear().catch(() => undefined);
}

/** The vault was locked, which has stopped and forgotten everything in Rust. */
export const dropCapture = () => set(null);
