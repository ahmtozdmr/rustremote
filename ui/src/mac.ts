// The Command key of macOS. Plain logic, also run by `npm --prefix ui test`.
//
// Ctrl belongs to the shell there (Ctrl+C, Ctrl+K, Ctrl+D), so the app's own
// keys are on Command. The texts name the Ctrl keys; they are changed here.

/** Whether the app runs on macOS. */
export const isMac = typeof navigator !== "undefined" && /^Mac/.test(navigator.platform ?? "");

/** The key that belongs to the app and not to the program in a terminal. */
export function appKey(e: { ctrlKey: boolean; metaKey: boolean }, mac = isMac): boolean {
  return mac ? e.metaKey && !e.ctrlKey : e.ctrlKey || e.metaKey;
}

/** Cmd+Shift+Q logs the user out of macOS. */
export const QUICK_KEY = isMac ? "o" : "q";

/** Keys of the computer at the other end, which stay as they are. */
const REMOTE = new Set(["settings.rdp_clipboard.hint", "settings.vnc_clipboard.hint", "rdpcopy.ready", "copies.offered_hint", "copies.ready_hint", "shortcut.terminal_copy_mac"]);

/** A text with the keys of this system; `key` is its dictionary entry. */
export function withKeys(text: string, key?: string, mac = isMac): string {
  if (!mac || (key !== undefined && REMOTE.has(key)) || !/Ctrl|Strg/.test(text)) return text;
  return text.replace(/\b(?:Ctrl|Strg)\b/g, "Cmd").replace(/(Cmd\+(?:Shift|Umschalt|Mayús|Maj)\+)Q/g, "$1O");
}
