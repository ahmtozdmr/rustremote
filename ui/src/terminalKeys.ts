// Copy and paste keys of the terminal. Plain logic, also run by `npm --prefix ui test`.

import { isMac } from "./mac.ts";

interface Key {
  key: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}

/**
 * What a key means for the clipboard; null leaves it to the terminal.
 *
 * Ctrl+C copies only while text is selected, otherwise it must reach the
 * server as the interrupt. AltGr arrives as Ctrl+Alt and is never taken.
 * On macOS the menu bar copies and pastes with Command, Ctrl is the shell's.
 */
export function clipboardKey(e: Key, hasSelection: boolean, mac = isMac): "copy" | "paste" | "ignore" | null {
  if (mac || !e.ctrlKey || e.altKey || e.metaKey) return null;
  // Caps Lock and Shift turn the letter into a capital.
  const key = e.key.toLowerCase();
  if (key === "v") return "paste";
  if (key !== "c") return null;
  if (hasSelection) return "copy";
  return e.shiftKey ? "ignore" : null;
}

/** Whether a key pressed in the terminal is meant for the app: font size, search. */
export function terminalAppKey(e: Pick<Key, "ctrlKey" | "altKey" | "metaKey">, mac = isMac): boolean {
  return !e.altKey && (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey);
}
