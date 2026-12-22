import type { IBuffer, IBufferCell, IDecoration, IDisposable, IMarker, Terminal } from "@xterm/xterm";
import { colourFor, highlightLine, waitingDevice } from "./highlight";

/** A wrapped line is followed at most this far above and below the screen. */
const MAX_WRAP = 40;

/**
 * Colours the visible lines with decorations. Those only change how cells are
 * drawn: the buffer, and with it copied text and the session log, stays as the
 * server sent it. Cells the server coloured itself are left alone, and so are
 * full-screen programs (alternate buffer).
 */
export class TerminalHighlighter implements IDisposable {
  private readonly term: Terminal;
  private readonly subscriptions: IDisposable[];
  private readonly devices = new Set<string>();
  /** Key: "row:column:width:colour", see `wanted`. */
  private readonly decorations = new Map<string, IDecoration>();
  private enabled: boolean;
  private drawn = "";

  constructor(term: Terminal, enabled: boolean) {
    this.term = term;
    this.enabled = enabled;
    this.subscriptions = [
      term.onWriteParsed(() => this.update()),
      // Scrolling and resizing: only when other lines came into view.
      term.onRender(() => {
        if (this.view() !== this.drawn) this.update();
      }),
      term.buffer.onBufferChange(() => this.update()),
    ];
  }

  setEnabled(enabled: boolean) {
    this.enabled = enabled;
    this.update();
  }

  /** Colours everything again, e.g. after a theme change. */
  refresh() {
    this.clear();
    this.update();
  }

  dispose() {
    for (const s of this.subscriptions) s.dispose();
    this.clear();
  }

  private view(): string {
    const { viewportY, type } = this.term.buffer.active;
    return `${type}:${viewportY}:${this.term.rows}:${this.term.cols}`;
  }

  private clear() {
    for (const d of this.decorations.values()) d.dispose();
    this.decorations.clear();
  }

  private update() {
    this.drawn = this.view();
    const buffer = this.term.buffer.active;
    if (!this.enabled || buffer.type !== "normal") {
      this.clear();
      return;
    }
    this.learnDevice(buffer);
    this.apply(this.wanted(buffer));
  }

  private learnDevice(buffer: IBuffer) {
    const line = buffer.getLine(buffer.baseY + buffer.cursorY);
    if (!line || line.isWrapped) return;
    const device = waitingDevice(line.translateToString(false, 0, buffer.cursorX));
    if (device !== null) this.devices.add(device);
  }

  /** Every coloured run of cells on the screen, as "row:column:width:colour". */
  private wanted(buffer: IBuffer): Set<string> {
    const wanted = new Set<string>();
    const cell = buffer.getNullCell();
    const bottom = Math.min(buffer.viewportY + this.term.rows, buffer.length);
    let top = buffer.viewportY;
    for (let i = 0; i < MAX_WRAP && top > 0 && buffer.getLine(top)?.isWrapped; i++) top--;
    while (top < bottom) {
      let end = top + 1;
      while (end < buffer.length && end < bottom + MAX_WRAP && buffer.getLine(end)?.isWrapped) end++;
      this.colourLine(buffer, top, end, cell, wanted);
      top = end;
    }
    return wanted;
  }

  /** One logical line: the rows `top` up to (not including) `end`. */
  private colourLine(buffer: IBuffer, top: number, end: number, cell: IBufferCell, wanted: Set<string>) {
    const cols = this.term.cols;
    let text = "";
    for (let row = top; row < end; row++) text += buffer.getLine(row)?.translateToString(row === end - 1) ?? "";
    if (text.trim() === "") return;
    // String offset -> cell index; only needed when a character can take two cells or two units.
    const cells = /^[\x20-\x7e]*$/.test(text) ? null : cellIndexes(buffer, top, end, cell);
    for (const span of highlightLine(text, this.devices)) {
      const colour = colourFor(span.kind, this.term.options.theme);
      const first = cells ? cells[span.start] : span.start;
      const last = cells ? cells[span.end - 1] : span.end - 1;
      if (first === undefined || last === undefined || !this.isPlain(buffer, top, first, last, cell)) continue;
      for (let from = first; from <= last; ) {
        const row = Math.floor(from / cols);
        const to = Math.min(last, (row + 1) * cols - 1);
        wanted.add(`${top + row}:${from % cols}:${to - from + 1}:${colour}`);
        from = to + 1;
      }
    }
  }

  private isPlain(buffer: IBuffer, top: number, first: number, last: number, cell: IBufferCell): boolean {
    const cols = this.term.cols;
    for (let i = first; i <= last; i++) {
      const c = buffer.getLine(top + Math.floor(i / cols))?.getCell(i % cols, cell);
      if (!c || !c.isFgDefault() || !c.isBgDefault() || c.isInverse() || c.isInvisible()) return false;
    }
    return true;
  }

  private apply(wanted: Set<string>) {
    for (const [key, decoration] of this.decorations) {
      if (wanted.has(key)) continue;
      decoration.dispose();
      this.decorations.delete(key);
    }
    for (const key of wanted) {
      if (this.decorations.has(key)) continue;
      const [row, x, width, foregroundColor] = key.split(":");
      const decoration = this.term.registerDecoration({ marker: fixedMarker(Number(row)), x: Number(x), width: Number(width), foregroundColor });
      if (decoration) this.decorations.set(key, decoration);
    }
  }
}

/**
 * A marker that stays on its row. xterm's own markers are disposed when a part of
 * the screen is cleared and get line -1 before their decoration is looked up in a
 * list sorted by line: it is not found, stays in the list and breaks its order.
 * The rows are worked out again after every write, so nothing has to move here.
 */
function fixedMarker(line: number): IMarker {
  const nothing = { dispose: () => undefined };
  return { id: -1, isDisposed: false, line, onDispose: () => nothing, ...nothing };
}

/** For every UTF-16 unit of the joined text of the rows, the cell it is drawn in. */
function cellIndexes(buffer: IBuffer, top: number, end: number, cell: IBufferCell): number[] {
  const indexes: number[] = [];
  let index = 0;
  for (let row = top; row < end; row++) {
    const line = buffer.getLine(row);
    if (!line) continue;
    for (let x = 0; x < line.length; x++, index++) {
      const c = line.getCell(x, cell);
      if (!c || c.getWidth() === 0) continue;
      for (let i = 0; i < Math.max(1, c.getChars().length); i++) indexes.push(index);
    }
  }
  return indexes;
}
