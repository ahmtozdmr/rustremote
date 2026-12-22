// Copy and paste keys of the terminal. Plain logic, also run by `npm --prefix ui test`.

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
 */
export function clipboardKey(e: Key, hasSelection: boolean): "copy" | "paste" | "ignore" | null {
  if (!e.ctrlKey || e.altKey || e.metaKey) return null;
  // Caps Lock and Shift turn the letter into a capital.
  const key = e.key.toLowerCase();
  if (key === "v") return "paste";
  if (key !== "c") return null;
  if (hasSelection) return "copy";
  return e.shiftKey ? "ignore" : null;
}
