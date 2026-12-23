import type { ITheme } from "@xterm/xterm";

/**
 * Finds the parts of a terminal line worth a colour: the prompt, the typed
 * command, state words and IP addresses. Works on plain text only, so it needs
 * nothing from the server (switches send no colours at all).
 */
export type Kind = "prompt" | "command" | "option" | "error" | "warning" | "ok" | "address";

/** `start` and `end` are string offsets; spans are sorted and do not overlap. */
export interface Span {
  start: number;
  end: number;
  kind: Kind;
}

/**
 * The theme's own colour, else one that is readable on a dark or on a light
 * background (xterm's defaults for red and magenta are too dim on black).
 */
const COLOURS: Record<Kind, { theme: keyof ITheme; dark: string; light: string }> = {
  prompt: { theme: "green", dark: "#8ae234", light: "#15803d" },
  command: { theme: "blue", dark: "#729fcf", light: "#1d4ed8" },
  option: { theme: "cyan", dark: "#34e2e2", light: "#0e7490" },
  error: { theme: "red", dark: "#ff6b6b", light: "#b91c1c" },
  warning: { theme: "yellow", dark: "#fce94f", light: "#a16207" },
  ok: { theme: "green", dark: "#8ae234", light: "#15803d" },
  address: { theme: "magenta", dark: "#c792ea", light: "#7e22ce" },
};

const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));

/** WCAG contrast ratio (1..21) of two `#rrggbb` colours. */
function contrast(a: string, b: string): number {
  const luminance = (hex: string) => {
    const [r, g, bl] = channels(hex).map((c) => (c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** Below this a theme's colour is lost on its background; its bright variant is used if that is clearer. */
const TOO_DIM = 2.5;

export function colourFor(kind: Kind, theme: ITheme | undefined): string {
  const { theme: name, dark, light } = COLOURS[kind];
  const background = theme?.background ?? "#000000";
  const themed = theme?.[name];
  if (typeof themed === "string") {
    const bright = theme?.[`bright${name[0].toUpperCase()}${name.slice(1)}` as keyof ITheme];
    const own = contrast(themed, background);
    return own < TOO_DIM && typeof bright === "string" && contrast(bright, background) > own ? bright : themed;
  }
  const [r, g, b] = channels(background);
  return r + g + b > 3 * 128 ? light : dark;
}

/** Lines longer than this are left alone (minified files, base64). */
const MAX_LINE = 4000;

// user@host:dir$  /  [user@host dir]#  /  [admin@MikroTik] /ip>  /  (venv) user@host:~$  /  PS C:\>
const SHELL_PROMPT =
  /^(?:\([\w.-]+\) ?)?(?:[\w.-]+@[\w.-]+(?::[^$#%>]*|(?: [~/][^$#%>]*)?)[$#%>]|\[[\w.-]+@[\w.-]+[^\]]*\] ?(?:\/?[^$#%>]*)?[$#%>]|PS [A-Z]:\\[^>]*>)(?= |$)/;

// Switch#  /  Switch(config-if)#  /  RP/0/0/CPU0:xr1#  /  FGT (port1) #  /  <HUAWEI>  /  [~HUAWEI-GE1/0/1]
const DEVICE_PROMPT = /^(?:([A-Za-z][\w.:/-]{0,62}) ?(?:\([\w ./:-]{1,60}\))* ?[#>]|<([A-Za-z][\w.-]{0,62})>|\[[~*]?([A-Za-z][\w./-]{0,80})\])/;

/**
 * Device prompts look like ordinary text (`<html>`, `a>b`), so a name counts only
 * after the cursor was seen waiting right behind it. Returns that name.
 */
export function waitingDevice(textBeforeCursor: string): string | null {
  const match = DEVICE_PROMPT.exec(textBeforeCursor);
  if (!match || textBeforeCursor.slice(match[0].length).trim() !== "") return null;
  return match[1] ?? match[2] ?? match[3] ?? null;
}

function promptLength(line: string, devices: ReadonlySet<string>): number {
  const shell = SHELL_PROMPT.exec(line);
  if (shell) return shell[0].length;
  const device = DEVICE_PROMPT.exec(line);
  const name = device?.[1] ?? device?.[2] ?? device?.[3];
  return device && name !== undefined && devices.has(name) ? device[0].length : 0;
}

const word = (alternatives: string) => `(?<![\\w./@-])(?:${alternatives})(?![\\w/@-]|\\.\\w)`;

/** "0 errors" and "no input errors" are good news. */
const NOT_NONE = "(?<!\\b(?:0|no|without) (?:\\w+ )?)";

const WORDS: [Kind, RegExp][] = [
  [
    "error",
    new RegExp(
      NOT_NONE +
        word(
          "err|errors?|fail|fails|failed|failures?|fatal|critical|panic|denied|refused|rejected|unreachable|invalid|incorrect|" +
            "down|offline|inactive|dead|err-?disabled|timed out|timeout|not (?:found|running|connected|active|ready|responding|recognized)|" +
            "no such file or directory|no route to host",
        ),
      "gi",
    ),
  ],
  ["warning", new RegExp(NOT_NONE + word("warn|warnings?|deprecated|degraded|suspended|disabled|notconnect|not ?present|unknown|pending"), "gi")],
  ["ok", // Not a heading: "Active: failed", or "OK?" above a table.
    new RegExp(word("ok|success|successful|successfully|succeeded|up|online|connected|enabled|active|running|passed|established") + "(?![:?])", "gi")],
];

const OCTET = "(?:25[0-5]|2[0-4]\\d|1?\\d?\\d)";
const IPV4 = new RegExp(`(?<![\\w.-])(?:${OCTET}\\.){3}${OCTET}(?:/(?:3[0-2]|[12]?\\d)(?!\\d))?(?![\\w-]|\\.\\d)`, "g");
const IPV6 = /(?<![\w:.])[0-9a-f]{0,4}(?::[0-9a-f]{0,4}){2,7}(?:\/\d{1,3})?(?![\w:])/gi;

function isIpv6(text: string): boolean {
  const address = text.split("/")[0];
  if (!/[0-9a-f]/i.test(address) || address.includes(":::")) return false;
  const shortened = address.split("::").length - 1;
  if (shortened === 0) return address.split(":").length === 8 && !address.startsWith(":") && !address.endsWith(":");
  // Without a digit it is more likely code than an address: `ab::cd`.
  return shortened === 1 && /\d/.test(address);
}

function addresses(text: string, offset: number): Span[] {
  const spans: Span[] = [];
  for (const m of text.matchAll(IPV4)) spans.push({ start: offset + m.index, end: offset + m.index + m[0].length, kind: "address" });
  for (const m of text.matchAll(IPV6)) {
    if (isIpv6(m[0])) spans.push({ start: offset + m.index, end: offset + m.index + m[0].length, kind: "address" });
  }
  return spans;
}

/** Command names (the first word, and the first after a pipe or `;`) and their options. */
function commandSpans(text: string, offset: number): Span[] {
  const spans: Span[] = [];
  let first = true;
  for (const m of text.matchAll(/"(?:[^"\\]|\\.)*"?|'[^']*'?|&&|\|\|?|;|[^\s"'|;&]+|&/g)) {
    const token = m[0];
    const start = offset + m.index;
    if (/^(?:&&?|\|\|?|;)$/.test(token)) first = true;
    else if (first) {
      spans.push({ start, end: start + token.length, kind: "command" });
      // The command itself follows: `sudo systemctl`, `LANG=C ls`.
      first = token === "sudo" || /^\w+=/.test(token);
    } else if (/^--?[A-Za-z]/.test(token) && /\s/.test(text[m.index - 1] ?? "")) {
      spans.push({ start, end: start + token.length, kind: "option" });
    }
  }
  return spans;
}

/** Keeps the earlier entries of the list where two overlap. */
function withoutOverlaps(spans: Span[]): Span[] {
  const kept: Span[] = [];
  for (const span of spans) {
    if (!kept.some((k) => span.start < k.end && k.start < span.end)) kept.push(span);
  }
  return kept.sort((a, b) => a.start - b.start);
}

export function highlightLine(line: string, devices: ReadonlySet<string>): Span[] {
  if (line.length > MAX_LINE) return [];
  const prompt = promptLength(line, devices);
  if (prompt > 0) {
    const command = line.slice(prompt);
    return withoutOverlaps([{ start: 0, end: prompt, kind: "prompt" }, ...addresses(command, prompt), ...commandSpans(command, prompt)]);
  }
  const spans = addresses(line, 0);
  for (const [kind, pattern] of WORDS) {
    for (const m of line.matchAll(pattern)) spans.push({ start: m.index, end: m.index + m[0].length, kind });
  }
  return withoutOverlaps(spans);
}
