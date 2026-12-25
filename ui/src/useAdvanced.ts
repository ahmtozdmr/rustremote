import { useSyncExternalStore } from "react";

let current = true;
const listeners = new Set<() => void>();

export function applyAdvanced(advanced: boolean) {
  if (advanced === current) return;
  current = advanced;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Advanced mode is on; re-renders the calling component when it changes. */
export const useAdvanced = (): boolean => useSyncExternalStore(subscribe, () => current);
