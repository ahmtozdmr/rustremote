import { useSyncExternalStore } from "react";
import { fill } from "../fillText.ts";
import { withKeys } from "../mac.ts";
import en from "./en.ts";
import tr from "./tr.ts";

/**
 * Dependency-free i18n. Adding a language = adding a dictionary file, the texts
 * of the ready-made commands (`data/packs.<lang>.json`) and one entry in
 * `LOCALES`; missing keys fall back to English, then to the key.
 *
 * English and Turkish are always there. The other languages are files of their
 * own in the app, read when they are chosen; nothing is downloaded.
 *
 * `{n}` is filled from the variables. `{n|file|files}` writes the first text
 * for one and the second for more, by the rules of the language (French counts
 * 0 as one). `npm --prefix ui run check` compares the languages.
 */
export type Dict = Record<string, string>;

interface Loaded {
  dict: Dict;
  /** Texts of the ready-made commands by their English text. */
  packs?: Dict;
}

export interface Locale {
  name: string;
  /** No native speaker has read the texts yet. */
  beta?: boolean;
  load: Loaded | (() => Promise<Loaded>);
}

type Module = Promise<{ default: Dict }>;
const both = (dict: Module, packs: Module) => Promise.all([dict, packs]).then(([d, p]) => ({ dict: d.default, packs: p.default }));

export const LOCALES: Record<string, Locale> = {
  en: { name: "English", load: { dict: en } },
  tr: { name: "Türkçe", load: { dict: tr } },
  de: { name: "Deutsch", beta: true, load: () => both(import("./de.ts"), import("../data/packs.de.json", { with: { type: "json" } })) },
  es: { name: "Español", beta: true, load: () => both(import("./es.ts"), import("../data/packs.es.json", { with: { type: "json" } })) },
  fr: { name: "Français", beta: true, load: () => both(import("./fr.ts"), import("../data/packs.fr.json", { with: { type: "json" } })) },
};

/** Name in the language lists. */
export const localeTitle = (locale: Locale) => (locale.beta ? `${locale.name} (beta)` : locale.name);

export const FALLBACK_LANG = "en";

const FALLBACK: Loaded = { dict: en };
let current = FALLBACK_LANG;
let texts = FALLBACK;
/** The language asked for last; differs from `current` while it is read. */
let wanted = FALLBACK_LANG;
let suggested: string | null = null;
const listeners = new Set<() => void>();

/** Language to start with instead of the one of the system, as chosen in the installer. */
export function suggestLang(lang: string | null | undefined) {
  suggested = lang && lang in LOCALES ? lang : null;
}

/** Language to start with: the one of the installer, else of the system, else English. */
export function detectLang(): string {
  if (suggested) return suggested;
  const base = (navigator.languages?.[0] ?? navigator.language ?? "").toLowerCase().split("-")[0];
  return base in LOCALES ? base : FALLBACK_LANG;
}

export function getLang(): string {
  return current;
}

function use(lang: string, loaded: Loaded) {
  // Keeps CSS `text-transform` (e.g. Turkish dotted İ) in step with the UI language.
  document.documentElement.lang = lang;
  if (lang === current) return;
  current = lang;
  texts = loaded;
  for (const l of listeners) l();
}

/** Switches the language; the texts change once they are read. */
export async function setLang(lang: string | null | undefined): Promise<void> {
  const next = lang && lang in LOCALES ? lang : FALLBACK_LANG;
  wanted = next;
  const { load } = LOCALES[next];
  if (typeof load !== "function") return use(next, load);
  if (next === current) return use(next, texts);
  try {
    const loaded = await load();
    if (wanted === next) use(next, loaded);
  } catch (err) {
    console.error(`language ${next}:`, err);
  }
}

/** Translate `key`; `{name}` placeholders are filled from `vars`. */
export function t(key: string, vars?: Record<string, string | number>): string {
  const own = texts.dict[key];
  const text = withKeys(own ?? en[key] ?? key, key);
  return vars ? fill(text, vars, own === undefined ? FALLBACK_LANG : current) : text;
}

/** Text of a ready-made command in the current language, by its English text. */
export const packText = (english: string): string | undefined => texts.packs?.[english];

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Re-render the calling component when the language changes. */
export function useLang(): string {
  return useSyncExternalStore(subscribe, getLang);
}
