// Reads what a terminal shows as lines of text, wrapped rows joined.
import type { IBuffer, IMarker, Terminal } from "@xterm/xterm";
import type { PasteView } from "./safePaste";

/** First row of the line that `row` belongs to. */
function lineStart(buffer: IBuffer, row: number): number {
  let top = row;
  while (top > 0 && buffer.getLine(top)?.isWrapped) top--;
  return top;
}

/** Complete lines from row `from` up to, not including, row `to`. */
function linesBetween(buffer: IBuffer, from: number, to: number): string[] {
  const lines: string[] = [];
  for (let row = from; row < to; row++) {
    const line = buffer.getLine(row);
    if (!line) continue;
    const wrapsOn = buffer.getLine(row + 1)?.isWrapped === true && row + 1 < to;
    const text = line.translateToString(!wrapsOn);
    if (line.isWrapped && lines.length > 0) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  return lines;
}

const cursorRow = (buffer: IBuffer) => buffer.baseY + buffer.cursorY;

/** The line of the cursor up to the cursor; empty while a program has the whole screen. */
export function cursorLine(term: Terminal): string {
  const buffer = term.buffer.active;
  if (buffer.type === "alternate") return "";
  const row = cursorRow(buffer);
  let text = "";
  for (let at = lineStart(buffer, row); at < row; at++) text += buffer.getLine(at)?.translateToString(false) ?? "";
  const line = buffer.getLine(row);
  // Text right of the cursor means that somebody is editing a line: then nothing waits behind the prompt.
  return text + (line?.translateToString(true, buffer.cursorX).trim() ? line.translateToString(true) : (line?.translateToString(false, 0, buffer.cursorX) ?? ""));
}

/** Remembers where a line was typed; what follows it is the answer. */
export function markAnswer(term: Terminal): { view: () => PasteView; dispose: () => void } {
  const buffer = term.buffer.active;
  const row = cursorRow(buffer);
  const marker = term.registerMarker(lineStart(buffer, row) - row);
  return {
    view: () => {
      const now = term.buffer.active;
      const end = lineStart(now, cursorRow(now));
      // The marker is gone when the screen was cleared; then only what is visible is left.
      const start = marker.isDisposed ? now.baseY - 1 : marker.line;
      const lines = marker.isDisposed ? ["", ...linesBetween(now, now.baseY, end)] : linesBetween(now, start, end);
      return { cursor: cursorLine(term), below: end > start, lines };
    },
    dispose: () => marker.dispose(),
  };
}

/** Calls `onLine` once for every line that is complete. */
export function lineReader(term: Terminal, onLine: (text: string) => void): () => void {
  let mark: IMarker | null = null;
  return () => {
    const buffer = term.buffer.active;
    if (buffer.type === "alternate") return;
    const row = cursorRow(buffer);
    const end = lineStart(buffer, row);
    if (mark && !mark.isDisposed) {
      if (mark.line === end) return;
      for (const line of linesBetween(buffer, mark.line, end)) onLine(line);
    }
    mark?.dispose();
    mark = term.registerMarker(end - row);
  };
}
