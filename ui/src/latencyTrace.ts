// The small latency graph of the status bar. Plain logic, also run by `npm --prefix ui test`.

/** Checks kept for each address. */
export const TRACE_LENGTH = 18;
/** Addresses kept, so that going back to a tab still shows its line. */
const MAX_ADDRESSES = 100;
/** A quiet line stays flat: differences below this many milliseconds are no peaks. */
const MIN_SCALE_MS = 20;

/** Last results of each address, oldest first; null = no answer. */
export type Traces = Map<string, (number | null)[]>;

export function addToTrace(traces: Traces, address: string, latencyMs: number | null): void {
  const past = traces.get(address) ?? [];
  // Set again, so that the address used last is the last one to be dropped.
  traces.delete(address);
  traces.set(address, [...past, latencyMs].slice(-TRACE_LENGTH));
  if (traces.size > MAX_ADDRESSES) traces.delete(traces.keys().next().value!);
}

/** SVG path of the results in a box of this size, the newest at the right edge; a missing answer leaves a gap. */
export function tracePath(past: (number | null)[], width: number, height: number): string {
  const top = Math.max(MIN_SCALE_MS, ...past.map((ms) => ms ?? 0));
  const step = width / (TRACE_LENGTH - 1);
  const start = TRACE_LENGTH - past.length;
  let pen = "M";
  let path = "";
  past.forEach((ms, i) => {
    if (ms === null) {
      pen = "M";
      return;
    }
    path += `${pen}${((start + i) * step).toFixed(1)} ${(height - (ms / top) * height).toFixed(1)}`;
    pen = "L";
  });
  return path;
}
