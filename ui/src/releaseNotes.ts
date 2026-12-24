// Release notes are Markdown written on GitHub. They are shown as plain text
// lines, never as HTML. Plain logic, also run by `npm --prefix ui test`.

export interface NoteLine {
  kind: "heading" | "item" | "text";
  text: string;
}

/** Drop inline Markdown marks; a link keeps only its label. */
function plain(text: string): string {
  return text
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .trim();
}

/** Longest line that can pass for a heading in notes without marks. */
const HEADING_CHARS = 60;

/**
 * Notes pasted on GitHub without their Markdown marks: a short line without a
 * full stop is a heading, the lines below it are its items.
 */
function guessKinds(lines: NoteLine[]): NoteLine[] {
  const heading = lines.map(({ text }, i) => i + 1 < lines.length && text.length <= HEADING_CHARS && !/[.!?:;,)]$/.test(text));
  // One sentence without a stop is no reason to restyle the whole text.
  if (!heading[0]) return lines;
  return lines.map(({ text }, i) => ({ kind: heading[i] ? "heading" : "item", text }));
}

export function parseNotes(markdown: string): NoteLine[] {
  const lines: NoteLine[] = [];
  for (const raw of markdown.split(/\r?\n/)) {
    const line = raw.trim();
    const heading = /^#{1,6}\s+(.*)$/.exec(line);
    const item = /^[-*+]\s+(.*)$/.exec(line);
    const text = plain(heading?.[1] ?? item?.[1] ?? line);
    // Empty lines, rules and code fences carry no text.
    if (!text || /^([-*_])\1{2,}$/.test(text) || text.startsWith("```")) continue;
    const last = lines.at(-1);
    // An indented line goes on with the item above it.
    if (!heading && !item && last?.kind === "item" && /^\s{2,}/.test(raw)) last.text += ` ${text}`;
    else lines.push({ kind: heading ? "heading" : item ? "item" : "text", text });
  }
  return lines.every((line) => line.kind === "text") ? guessKinds(lines) : lines;
}
