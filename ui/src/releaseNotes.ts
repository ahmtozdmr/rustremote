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

export function parseNotes(markdown: string): NoteLine[] {
  const lines: NoteLine[] = [];
  for (const raw of markdown.split(/\r?\n/)) {
    const line = raw.trim();
    const heading = /^#{1,6}\s+(.*)$/.exec(line);
    const item = /^[-*+]\s+(.*)$/.exec(line);
    const text = plain(heading?.[1] ?? item?.[1] ?? line);
    // Empty lines, rules and code fences carry no text.
    if (!text || /^([-*_])\1{2,}$/.test(text) || text.startsWith("```")) continue;
    lines.push({ kind: heading ? "heading" : item ? "item" : "text", text });
  }
  return lines;
}
