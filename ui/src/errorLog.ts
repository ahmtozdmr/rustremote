import { api } from "./api";

/** Same text within this time is logged once: a failing render can repeat many times a second. */
const REPEAT_MS = 10_000;
const recent = new Map<string, number>();

/** Browser notices that are not errors. */
const IGNORED = /^ResizeObserver loop/;

/** Write a UI error to `app.log`. Never throws. */
export function logError(kind: string, error: unknown, extra?: string) {
  const err = error instanceof Error ? error : null;
  const message =
    err?.message ??
    (typeof error === "object" && error !== null && "message" in error ? String((error as { message: unknown }).message) : String(error));
  if (IGNORED.test(message)) return;
  const now = Date.now();
  if (now - (recent.get(message) ?? -Infinity) < REPEAT_MS) return;
  recent.set(message, now);
  const stack = [err?.stack, extra].filter(Boolean).join("\n");
  void api.logFrontendError(kind, message, stack || null).catch(() => undefined);
}

/** Log uncaught errors and rejected promises. */
export function installErrorLog() {
  window.addEventListener("error", (e) => logError("error", e.error ?? e.message, `${e.filename}:${e.lineno}:${e.colno}`));
  window.addEventListener("unhandledrejection", (e) => logError("unhandledrejection", e.reason));
}
