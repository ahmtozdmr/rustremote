import type { ITheme } from "@xterm/xterm";
import { t } from "./i18n";

/**
 * Theme registry: the only place where a theme is defined. Each entry drives
 * both the UI (Tailwind colour variables on <html>) and the terminal (xterm.js),
 * so adding a theme means adding one entry here.
 *
 * The UI is written with Tailwind's slate scale for a dark look; light themes
 * mirror that scale (50 <-> 950, ...) and soften the accent tints.
 */
export interface ThemeDef {
  /** Stored in the settings; never rename. */
  id: string;
  name: string | { key: string };
  mode: "dark" | "light";
  /** Tailwind colour overrides, without the `--color-` prefix. */
  ui: Record<string, string>;
  terminal: ITheme;
  /** Lets xterm.js adjust text colours that are too close to the background. */
  minContrast?: number;
}

const SOLARIZED_ACCENTS = {
  red: "#dc322f",
  green: "#859900",
  yellow: "#b58900",
  blue: "#268bd2",
  magenta: "#d33682",
  cyan: "#2aa198",
  brightRed: "#cb4b16",
  brightMagenta: "#6c71c4",
};

const LIGHT_UI: Record<string, string> = {
  "slate-50": "oklch(12.9% 0.042 264.695)",
  "slate-100": "oklch(20.8% 0.042 265.755)",
  "slate-200": "oklch(27.9% 0.041 260.031)",
  "slate-300": "oklch(37.2% 0.044 257.287)",
  "slate-400": "oklch(44.6% 0.043 257.281)",
  "slate-500": "oklch(55.4% 0.046 257.417)",
  "slate-600": "oklch(70.4% 0.04 256.788)",
  "slate-700": "oklch(86.9% 0.022 252.894)",
  "slate-800": "oklch(92.9% 0.013 255.508)",
  "slate-900": "oklch(96.8% 0.007 247.896)",
  "slate-950": "oklch(98.4% 0.003 247.858)",
  "sky-900": "oklch(90.1% 0.058 230.902)",
  "sky-950": "oklch(95.1% 0.026 236.824)",
  "sky-200": "oklch(39.1% 0.09 240.876)",
  "sky-300": "oklch(44.3% 0.11 240.79)",
  "sky-400": "oklch(50% 0.134 242.749)",
  "emerald-900": "oklch(95% 0.052 163.051)",
  "emerald-300": "oklch(43.2% 0.095 166.913)",
  "emerald-400": "oklch(50.8% 0.118 165.612)",
  "red-900": "oklch(93.6% 0.032 17.717)",
  "red-950": "oklch(97.1% 0.013 17.38)",
  "red-300": "oklch(44.4% 0.177 26.899)",
  "red-400": "oklch(50.5% 0.213 27.518)",
  "teal-900": "oklch(95.3% 0.051 180.801)",
  "teal-300": "oklch(43.7% 0.078 188.216)",
  "amber-300": "oklch(55.5% 0.163 48.998)",
  "amber-400": "oklch(55.5% 0.163 48.998)",
  "violet-400": "oklch(49.1% 0.27 292.581)",
};

const LIGHT_ANSI: ITheme = {
  black: "#0f172a",
  white: "#64748b",
  brightWhite: "#334155",
  yellow: "#a16207",
  brightYellow: "#854d0e",
  green: "#15803d",
  brightGreen: "#166534",
};

/** `amount` (0..1) of `b` mixed into `a`; both `#rrggbb`. */
function mix(a: string, b: string, amount: number): string {
  const channel = (hex: string, i: number) => parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16);
  return `#${[0, 1, 2]
    .map((i) =>
      Math.round(channel(a, i) * (1 - amount) + channel(b, i) * amount)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}

/**
 * Theme from a terminalpalette.org palette. The site publishes only background,
 * foreground and cursor (as set in PuTTY), so the UI scale is mixed from those
 * three. ANSI colours are not published: dark palettes keep the xterm.js
 * defaults, light ones those of our light theme, both with a contrast floor.
 */
function palette(id: string, name: string, mode: ThemeDef["mode"], bg: string, fg: string, cursor: string): ThemeDef {
  const light = mode === "light";
  const tone = (amount: number) => mix(bg, fg, amount);
  // Light palettes come with darker cursor colours: less black for buttons, more text colour for links.
  const button = (amount: number) => mix(cursor, "#000000", light ? amount / 2 : amount);
  return {
    id,
    name,
    mode,
    ui: {
      ...(light ? LIGHT_UI : {}),
      "slate-50": fg,
      "slate-100": fg,
      "slate-200": tone(0.95),
      "slate-300": tone(0.88),
      "slate-400": tone(light ? 0.82 : 0.78),
      "slate-500": tone(light ? 0.74 : 0.66),
      "slate-600": tone(0.48),
      "slate-700": tone(0.24),
      "slate-800": tone(0.13),
      "slate-900": tone(0.06),
      "slate-950": bg,
      "sky-200": mix(cursor, fg, 0.65),
      "sky-300": mix(cursor, fg, 0.5),
      "sky-400": mix(cursor, fg, light ? 0.35 : 0.2),
      "sky-500": button(0.25),
      "sky-600": button(0.4),
      "sky-700": button(0.48),
      "sky-800": button(0.55),
      "sky-900": mix(bg, cursor, 0.3),
      "sky-950": mix(bg, cursor, 0.18),
    },
    terminal: {
      ...(light ? LIGHT_ANSI : {}),
      background: bg,
      foreground: fg,
      cursor,
      cursorAccent: bg,
      selectionBackground: tone(0.25),
    },
    minContrast: 4.5,
  };
}

export const THEMES: ThemeDef[] = [
  {
    id: "dark",
    name: { key: "theme.dark" },
    mode: "dark",
    ui: {},
    terminal: {
      background: "#020617",
      foreground: "#e2e8f0",
      cursor: "#e2e8f0",
      selectionBackground: "#334155",
    },
  },
  {
    id: "nord",
    name: { key: "theme.nord" },
    mode: "dark",
    ui: {
      "slate-50": "#f5f7fa",
      "slate-100": "#eceff4",
      "slate-200": "#e5e9f0",
      "slate-300": "#d8dee9",
      "slate-400": "#a9b2c3",
      "slate-500": "#7b88a1",
      "slate-600": "#616e88",
      "slate-700": "#4c566a",
      "slate-800": "#3b4252",
      "slate-900": "#2e3440",
      "slate-950": "#242933",
      "sky-300": "#8fbcbb",
      "sky-400": "#88c0d0",
      "sky-500": "#81a1c1",
      "sky-600": "#5e81ac",
      "sky-700": "#4c6f9a",
      "sky-800": "#415e85",
      "sky-900": "#3b4f6b",
      "sky-950": "#2f3d52",
    },
    terminal: {
      background: "#2e3440",
      foreground: "#d8dee9",
      cursor: "#d8dee9",
      selectionBackground: "#4c566a",
      black: "#3b4252",
      red: "#bf616a",
      green: "#a3be8c",
      yellow: "#ebcb8b",
      blue: "#81a1c1",
      magenta: "#b48ead",
      cyan: "#88c0d0",
      white: "#e5e9f0",
      brightBlack: "#4c566a",
      brightWhite: "#eceff4",
    },
  },
  {
    id: "high_contrast",
    name: { key: "theme.high_contrast" },
    mode: "dark",
    ui: {
      "slate-50": "#ffffff",
      "slate-100": "#ffffff",
      "slate-200": "#ffffff",
      "slate-300": "#ffffff",
      "slate-400": "#e6e6e6",
      "slate-500": "#c8c8c8",
      "slate-600": "#a0a0a0",
      "slate-700": "#8a8a8a",
      "slate-800": "#303030",
      "slate-900": "#0a0a0a",
      "slate-950": "#000000",
      "sky-400": "#5cd2ff",
      "sky-600": "#0a84ff",
      "sky-700": "#0066d6",
      "sky-900": "#003a80",
      "emerald-400": "#3dff9a",
      "red-400": "#ff6b6b",
      "amber-300": "#ffd84d",
    },
    terminal: {
      background: "#000000",
      foreground: "#ffffff",
      cursor: "#ffff00",
      selectionBackground: "#0050a0",
      brightBlack: "#a0a0a0",
    },
  },
  {
    id: "solarized_dark",
    name: { key: "theme.solarized_dark" },
    mode: "dark",
    ui: {
      "slate-50": "#fdf6e3",
      "slate-100": "#eee8d5",
      "slate-200": "#c5c8bd",
      "slate-300": "#93a1a1",
      "slate-400": "#839496",
      "slate-500": "#657b83",
      "slate-600": "#586e75",
      "slate-700": "#2b4f58",
      "slate-800": "#0b4351",
      "slate-900": "#073642",
      "slate-950": "#002b36",
      "sky-300": "#7fbbe8",
      "sky-400": "#4ea3e0",
      "sky-500": "#268bd2",
      "sky-600": "#1f78b8",
      "sky-700": "#1a6699",
      "sky-800": "#13507a",
      "sky-900": "#0e3f5f",
      "sky-950": "#0a3048",
    },
    terminal: {
      ...SOLARIZED_ACCENTS,
      background: "#002b36",
      foreground: "#839496",
      cursor: "#93a1a1",
      cursorAccent: "#002b36",
      selectionBackground: "#073642",
      black: "#073642",
      white: "#eee8d5",
      brightBlack: "#586e75",
      brightGreen: "#93a1a1",
      brightYellow: "#839496",
      brightBlue: "#657b83",
      brightCyan: "#93a1a1",
      brightWhite: "#fdf6e3",
    },
  },
  {
    id: "dracula",
    name: { key: "theme.dracula" },
    mode: "dark",
    ui: {
      "slate-50": "#f8f8f2",
      "slate-100": "#f0f0ea",
      "slate-200": "#e2e2dc",
      "slate-300": "#cfd0d8",
      "slate-400": "#a6accd",
      "slate-500": "#8b93c0",
      "slate-600": "#6272a4",
      "slate-700": "#4d5470",
      "slate-800": "#44475a",
      "slate-900": "#282a36",
      "slate-950": "#1e1f29",
      "sky-300": "#d6c1fb",
      "sky-400": "#bd93f9",
      "sky-500": "#a77bf3",
      "sky-600": "#8a5fd8",
      "sky-700": "#7048c8",
      "sky-800": "#573a9c",
      "sky-900": "#3d2d6b",
      "sky-950": "#2c2350",
    },
    terminal: {
      background: "#282a36",
      foreground: "#f8f8f2",
      cursor: "#f8f8f2",
      cursorAccent: "#282a36",
      selectionBackground: "#44475a",
      black: "#21222c",
      red: "#ff5555",
      green: "#50fa7b",
      yellow: "#f1fa8c",
      blue: "#bd93f9",
      magenta: "#ff79c6",
      cyan: "#8be9fd",
      white: "#f8f8f2",
      brightBlack: "#6272a4",
      brightRed: "#ff6e6e",
      brightGreen: "#69ff94",
      brightYellow: "#ffffa5",
      brightBlue: "#d6acff",
      brightMagenta: "#ff92df",
      brightCyan: "#a4ffff",
      brightWhite: "#ffffff",
    },
  },
  {
    id: "gruvbox_dark",
    name: { key: "theme.gruvbox_dark" },
    mode: "dark",
    ui: {
      "slate-50": "#fbf1c7",
      "slate-100": "#ebdbb2",
      "slate-200": "#d5c4a1",
      "slate-300": "#bdae93",
      "slate-400": "#a89984",
      "slate-500": "#928374",
      "slate-600": "#7c6f64",
      "slate-700": "#665c54",
      "slate-800": "#3c3836",
      "slate-900": "#282828",
      "slate-950": "#1d2021",
      "sky-300": "#fcd577",
      "sky-400": "#fabd2f",
      "sky-500": "#d79921",
      "sky-600": "#b57614",
      "sky-700": "#9a6512",
      "sky-800": "#7a500f",
      "sky-900": "#4f3a12",
      "sky-950": "#3a2c10",
    },
    terminal: {
      background: "#282828",
      foreground: "#ebdbb2",
      cursor: "#ebdbb2",
      cursorAccent: "#282828",
      selectionBackground: "#504945",
      black: "#282828",
      red: "#cc241d",
      green: "#98971a",
      yellow: "#d79921",
      blue: "#458588",
      magenta: "#b16286",
      cyan: "#689d6a",
      white: "#a89984",
      brightBlack: "#928374",
      brightRed: "#fb4934",
      brightGreen: "#b8bb26",
      brightYellow: "#fabd2f",
      brightBlue: "#83a598",
      brightMagenta: "#d3869b",
      brightCyan: "#8ec07c",
      brightWhite: "#ebdbb2",
    },
  },
  {
    id: "light",
    name: { key: "theme.light" },
    mode: "light",
    ui: LIGHT_UI,
    terminal: {
      ...LIGHT_ANSI,
      background: "#f8fafc",
      foreground: "#0f172a",
      cursor: "#0f172a",
      cursorAccent: "#f8fafc",
      selectionBackground: "#bfdbfe",
    },
  },
  {
    id: "solarized_light",
    name: { key: "theme.solarized_light" },
    mode: "light",
    ui: {
      ...LIGHT_UI,
      "slate-50": "#002b36",
      "slate-100": "#073642",
      "slate-200": "#2e4c55",
      "slate-300": "#586e75",
      "slate-400": "#657b83",
      "slate-500": "#839496",
      "slate-600": "#93a1a1",
      "slate-700": "#d3cbb7",
      "slate-800": "#e6dfcb",
      "slate-900": "#eee8d5",
      "slate-950": "#fdf6e3",
      "sky-200": "#1a5c8a",
      "sky-300": "#1f6fa8",
      "sky-400": "#268bd2",
      "sky-600": "#268bd2",
      "sky-700": "#1f78b8",
      "sky-900": "#d7e6ef",
      "sky-950": "#e9f1f2",
    },
    terminal: {
      ...SOLARIZED_ACCENTS,
      background: "#fdf6e3",
      foreground: "#657b83",
      cursor: "#586e75",
      cursorAccent: "#fdf6e3",
      selectionBackground: "#eee8d5",
      black: "#073642",
      white: "#93a1a1",
      brightBlack: "#586e75",
      brightGreen: "#586e75",
      brightYellow: "#657b83",
      brightBlue: "#839496",
      brightCyan: "#2aa198",
      brightWhite: "#002b36",
    },
  },
  // https://terminalpalette.org (read 2026-12-21)
  palette("obsidian", "Obsidian", "dark", "#121213", "#d2d0cc", "#6e7c86"),
  palette("midnight_blue", "Midnight Blue", "dark", "#111b2c", "#c8d2e2", "#5e86b4"),
  palette("ocean_glass", "Ocean Glass", "dark", "#17323e", "#d3dfe2", "#7fb0bc"),
  palette("blueprint", "Blueprint", "dark", "#123a6b", "#cfe6f5", "#6ec8e8"),
  palette("forest", "Forest", "dark", "#213c32", "#e5ded1", "#7fa87e"),
  palette("amber_terminal", "Amber Terminal", "dark", "#251e17", "#e0c9a6", "#e99800"),
  palette("copper", "Copper", "dark", "#241c18", "#e4d2c2", "#c4794b"),
  palette("oxblood", "Oxblood", "dark", "#4a1526", "#f2e3dc", "#e5806b"),
  palette("eclipse", "Eclipse", "dark", "#16151a", "#d4d1d8", "#9a7fb0"),
  palette("grape_shell", "Grape Shell", "dark", "#3b1e4a", "#e4d8ee", "#d96fbf"),
  palette("cape_cod_morning", "Cape Cod Morning", "light", "#f2f0e0", "#3b3a37", "#b07c3a"),
  palette("arctic_glass", "Arctic Glass", "light", "#e7f3f2", "#2e3639", "#3f7180"),
  palette("sage_field", "Sage Field", "light", "#edefe6", "#33372f", "#5f6f4c"),
  palette("whiskey", "Whiskey", "light", "#efe0c8", "#3a2e1f", "#8a5a22"),
  palette("apricot", "Apricot", "light", "#f7e6d6", "#3d3128", "#b85c2e"),
  palette("morning_mist", "Morning Mist", "light", "#edebf2", "#34323a", "#6f6a8c"),
];

/** Pseudo theme id: follow the operating system. */
export const SYSTEM_THEME = "system";

const byId = (id: string) => THEMES.find((d) => d.id === id);

/** Theme for a stored id; removed or unknown ids fall back to the default dark theme. */
export function resolveTheme(id: string, systemLight: boolean): ThemeDef {
  return byId(id === SYSTEM_THEME ? (systemLight ? "light" : "dark") : id) ?? THEMES[0];
}

/** Id to mark as current in pickers. */
export const selectedThemeId = (id: string) => (id === SYSTEM_THEME ? id : resolveTheme(id, false).id);

export const themeName = (d: ThemeDef) => (typeof d.name === "string" ? d.name : t(d.name.key));

/** Colours to show on the theme background: text and cursor, or text plus ANSI colours when the theme defines its own. */
export const swatches = ({ terminal: c, minContrast }: ThemeDef): string[] =>
  minContrast
    ? [c.foreground ?? "#ffffff", c.cursor ?? "#ffffff"]
    : // The fallbacks are the xterm.js defaults.
      [c.foreground ?? "#ffffff", c.red ?? "#cc0000", c.green ?? "#4e9a06", c.yellow ?? "#c4a000", c.blue ?? "#3465a4"];

let applied: string[] = [];

/** Put the theme's colours on <html>, removing those of the previous theme. */
export function applyTheme({ mode, ui }: ThemeDef) {
  const { style } = document.documentElement;
  for (const name of applied) style.removeProperty(name);
  applied = Object.keys(ui).map((k) => `--color-${k}`);
  for (const [k, v] of Object.entries(ui)) style.setProperty(`--color-${k}`, v);
  style.colorScheme = mode;
}
