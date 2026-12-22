import { useEffect, useLayoutEffect, useRef } from "react";
import { createEscapeStack } from "./escapeStack";

const stack = createEscapeStack();

/** Focus is in a terminal or a remote screen: Esc belongs to the remote side. */
export function remoteHasFocus(): boolean {
  return !!document.activeElement?.closest(".xterm, canvas");
}

/** The one Esc listener of the app. */
export function installEscape() {
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || remoteHasFocus()) return;
    if (stack.run()) e.preventDefault();
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}

/** Handle Esc at `level` while `active`. The handler returns false to pass it on. */
export function useEscape(level: number, handler: () => boolean | void, active = true) {
  const ref = useRef(handler);
  ref.current = handler;
  useEffect(() => (active ? stack.push(level, () => ref.current()) : undefined), [level, active]);
}

/**
 * A menu or dialog over the page: Esc closes it. A terminal below loses the
 * keyboard while it is open (keys would go to the server) and gets it back.
 */
export function useLayer(level: number, onClose: () => boolean | void) {
  useEscape(level, onClose);
  const before = useRef<HTMLElement | null>(null);
  const restore = useRef(0);
  useLayoutEffect(() => {
    window.clearTimeout(restore.current);
    if (remoteHasFocus()) {
      before.current = document.activeElement as HTMLElement;
      before.current.blur();
    }
    return () => {
      // Later: whatever opens next (rename box, dialog) takes the focus first.
      restore.current = window.setTimeout(() => {
        const el = before.current;
        if (el?.isConnected && document.activeElement === document.body) el.focus();
      });
    };
  }, []);
}
