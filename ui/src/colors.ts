// Colour marks of folders and hosts. The vault stores only the name, see
// `crates/core/src/colors.rs`. The tones are fixed, so "red" is the same red in
// every theme; text and backgrounds are mixed with the colours of the theme.
import type { CSSProperties } from "react";
import type { TabStatus } from "./components/TerminalView";

/** Class of the dot that shows the state of a tab. */
export const STATUS_DOT: Record<TabStatus, string> = {
  connecting: "bg-amber-400",
  connected: "bg-emerald-400",
  closed: "bg-slate-500",
  error: "bg-red-500",
};

const TONES: Record<string, string> = {
  red: "#ef4444",
  orange: "#f97316",
  yellow: "#eab308",
  green: "#22c55e",
  teal: "#14b8a6",
  blue: "#3b82f6",
  violet: "#8b5cf6",
  pink: "#ec4899",
};

export const COLOR_NAMES = Object.keys(TONES);

/** Tone of a stored name; `null` for no colour and for names of a newer version. */
export function tone(name: string | null | undefined): string | null {
  return (name && TONES[name]) || null;
}

/** Icon or text in the colour, readable on dark and light themes. */
export function markText(name: string | null | undefined): CSSProperties | undefined {
  const color = tone(name);
  return color ? { color: `color-mix(in oklab, ${color} 75%, var(--color-slate-100))` } : undefined;
}

/** Light tint laid over whatever background the element has. */
export function markTint(name: string | null | undefined): CSSProperties | undefined {
  const color = tone(name);
  if (!color) return undefined;
  const tint = `color-mix(in oklab, ${color} 16%, transparent)`;
  return { backgroundImage: `linear-gradient(${tint}, ${tint})` };
}

/** Colour of a tab's line (`--tone` in looks.css). */
export function lineTone(name: string | null | undefined): CSSProperties | undefined {
  const color = tone(name);
  return color ? ({ "--tone": color } as CSSProperties) : undefined;
}

/** A chosen row of a list: its faint text goes one step up to stay readable on the blue. */
export const PICKED_ROW = "bg-sky-900/60 [--color-slate-500:var(--color-slate-300)]";

/** The host or folder that a search found: amber, so that it differs from a row that is only chosen. */
export const FOUND_ROW = "bg-amber-500/25 ring-1 ring-inset ring-amber-400 [--color-slate-500:var(--color-slate-300)]";
/** The part of a text that matches the search. */
export const FOUND_TEXT = "rounded-sm bg-amber-500 text-black";
