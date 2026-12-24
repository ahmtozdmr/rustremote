import { useSyncExternalStore } from "react";
import { CLASSIC, type Look } from "./looks";

let current = CLASSIC;
const listeners = new Set<() => void>();

/** Show a look: looks.css reads the switches from <html>, components from `useLook`. */
export function applyLook(look: Look) {
  const { dataset } = document.documentElement;
  for (const name of ["fresh", "glow", "cabin"] as const) {
    if (look[name]) dataset[name] = "";
    else delete dataset[name];
  }
  if (look === current) return;
  current = look;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The look in use; re-renders the calling component when it changes. */
export const useLook = (): Look => useSyncExternalStore(subscribe, () => current);
