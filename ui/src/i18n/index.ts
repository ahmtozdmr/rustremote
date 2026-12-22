import { useSyncExternalStore } from "react";
import en from "./en";
import tr from "./tr";

/**
 * Dependency-free i18n. Adding a language = adding a dictionary file and one
 * line in `LOCALES`; missing keys fall back to English, then to the key.
 */
export type Dict = Record<string, string>;

export const LOCALES: Record<string, { name: string; dict: Dict }> = {
  en: { name: "English", dict: en },
  tr: { name: "Türkçe", dict: tr },
};

export const FALLBACK_LANG = "en";

let current = FALLBACK_LANG;
const listeners = new Set<() => void>();

/** Language suggested from the OS/browser: `tr*` → Turkish, otherwise English. */
export function detectLang(): string {
  const nav = (navigator.languages?.[0] ?? navigator.language ?? "").toLowerCase();
  const base = nav.split("-")[0];
  if (base === "tr") return "tr";
  return base in LOCALES ? base : FALLBACK_LANG;
}

export function getLang(): string {
  return current;
}

export function setLang(lang: string | null | undefined) {
  const next = lang && lang in LOCALES ? lang : FALLBACK_LANG;
  // Keeps CSS `text-transform` (e.g. Turkish dotted İ) in step with the UI language.
  document.documentElement.lang = next;
  if (next === current) return;
  current = next;
  for (const l of listeners) l();
}

/** Translate `key`; `{name}` placeholders are filled from `vars`. */
export function t(key: string, vars?: Record<string, string | number>): string {
  const text = LOCALES[current]?.dict[key] ?? LOCALES[FALLBACK_LANG].dict[key] ?? key;
  if (!vars) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Re-render the calling component when the language changes. */
export function useLang(): string {
  return useSyncExternalStore(subscribe, getLang);
}
