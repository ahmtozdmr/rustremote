// The lock screen over a page whose sessions go on.

/** Idle minutes until a new vault with a master password locks itself. */
export const NEW_VAULT_AUTO_LOCK = 15;

let locked = false;
const waiting = new Set<() => void>();

export const isLocked = () => locked;

export function setLocked(next: boolean) {
  locked = next;
  if (next) return;
  const ready = [...waiting];
  waiting.clear();
  for (const run of ready) run();
}

/** Run `action` now, or once the vault is open again. The result cancels it. */
export function whenUnlocked(action: () => void): () => void {
  if (!locked) {
    action();
    return () => undefined;
  }
  waiting.add(action);
  return () => void waiting.delete(action);
}

type KeyPress = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey">;

/** Keys with which the WebView loads the page again: the open sessions would lose their tabs. */
export const reloads = (e: KeyPress) => e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r");

/** Tells the lock screen which key was pressed; the page behind it does not listen to this. */
export const LOCK_KEY = "rustremote-lock-key";

/**
 * While locked no key gets to the listeners of the page behind the lock screen.
 * What a key does by itself in a field or on a button of the lock screen stays.
 * Has to be the first listener of the window.
 */
export function installLockGuard() {
  const guard = (e: KeyboardEvent) => {
    if (!locked) return;
    e.stopImmediatePropagation();
    if (reloads(e)) e.preventDefault();
    if (e.type === "keydown") window.dispatchEvent(new CustomEvent(LOCK_KEY, { detail: e.key }));
  };
  for (const type of ["keydown", "keypress", "keyup"] as const) window.addEventListener(type, guard, true);
}
