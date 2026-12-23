import type { IBuffer, IDecoration, IDisposable, IMarker, Terminal } from "@xterm/xterm";
import { cellIndexes, fixedMarker } from "./terminalLines";
import { findSpans, MAX_HITS, nextHit, sameHit, searchPattern, type Position, type SearchOptions } from "./terminalSearch";

/** Hit in the buffer; `length` cells, may go on in the next rows. */
interface Hit extends Position {
  length: number;
}

export interface FindState {
  /** From 1; 0 = none. */
  current: number;
  count: number;
  /** There may be more hits than `count`. */
  more: boolean;
  invalid: boolean;
}

const NOTHING: FindState = { current: 0, count: 0, more: false, invalid: false };
const COLOURS = {
  hit: { backgroundColor: "#7a5c00", foregroundColor: "#ffffff" },
  current: { backgroundColor: "#ffb000", foregroundColor: "#000000" },
};
/** Pause between two searches while output arrives, and as a multiple of the time one takes. */
const PAUSE_MS = 200;
const PAUSE_FACTOR = 10;

/**
 * Finds text in the scrollback and marks the hits on the screen. Like the
 * highlighter it only draws decorations; the buffer and the selection stay.
 */
export class TerminalFind implements IDisposable {
  private readonly subscriptions: IDisposable[];
  private readonly decorations: IDecoration[] = [];
  private pattern: RegExp | null = null;
  private hits: Hit[] = [];
  private at = -1;
  /** Follows the current hit while old lines drop out of the scrollback. */
  private place: { marker: IMarker; col: number } | null = null;
  private timer = 0;
  private pause = PAUSE_MS;
  private drawn = "";

  constructor(
    private readonly term: Terminal,
    private readonly onState: (state: FindState) => void,
  ) {
    this.subscriptions = [
      term.onWriteParsed(() => this.later()),
      term.onResize(() => this.later()),
      term.buffer.onBufferChange(() => {
        this.forget();
        this.later();
      }),
      term.onRender(() => {
        if (this.pattern && this.view() !== this.drawn) this.draw();
      }),
    ];
  }

  /** Look for something else; shows the newest hit at or above the screen's end. */
  search(query: string, options: SearchOptions) {
    this.pattern = searchPattern(query, options);
    this.forget();
    this.collect();
    this.step(true, this.screenEnd());
    if (query && !this.pattern) this.onState({ ...NOTHING, invalid: true });
  }

  /** To the next hit, `up` = towards older output. */
  step(up: boolean, from?: Position) {
    if (!this.pattern) return this.report();
    if (this.timer) this.collect();
    const start = from ?? this.position() ?? this.screenEnd();
    this.at = nextHit(this.hits, start, up);
    this.remember();
    this.reveal();
    this.draw();
    this.report();
  }

  dispose() {
    window.clearTimeout(this.timer);
    for (const s of this.subscriptions) s.dispose();
    this.pattern = null;
    this.forget();
    this.clear();
  }

  private later() {
    if (!this.pattern || this.timer) return;
    this.timer = window.setTimeout(() => {
      const kept = this.position();
      this.collect();
      this.at = this.hits.length === 0 ? -1 : kept ? sameHit(this.hits, kept) : nextHit(this.hits, this.screenEnd(), true);
      this.remember();
      this.draw();
      this.report();
    }, this.pause);
  }

  private screenEnd(): Position {
    const buffer = this.term.buffer.active;
    return { row: buffer.viewportY + this.term.rows, col: 0 };
  }

  private position(): Position | null {
    return this.place && !this.place.marker.isDisposed ? { row: this.place.marker.line, col: this.place.col } : null;
  }

  private forget() {
    this.place?.marker.dispose();
    this.place = null;
    this.at = -1;
  }

  private remember() {
    this.place?.marker.dispose();
    this.place = null;
    const hit = this.hits[this.at];
    const buffer = this.term.buffer.active;
    // The alternate buffer has no scrollback, nothing moves there.
    const marker = hit && this.term.registerMarker(hit.row - buffer.baseY - buffer.cursorY);
    if (marker) this.place = { marker, col: hit.col };
  }

  /** Read the whole buffer. */
  private collect() {
    window.clearTimeout(this.timer);
    this.timer = 0;
    this.hits = [];
    if (!this.pattern) return;
    const began = performance.now();
    const buffer = this.term.buffer.active;
    // The newest lines count if there are too many hits.
    for (let end = buffer.length; end > 0 && this.hits.length < MAX_HITS; ) {
      let top = end - 1;
      while (top > 0 && buffer.getLine(top)?.isWrapped) top--;
      this.hits.push(...this.inLine(buffer, top, end, this.pattern).reverse());
      end = top;
    }
    this.hits.reverse();
    this.pause = Math.max(PAUSE_MS, (performance.now() - began) * PAUSE_FACTOR);
  }

  /** One logical line: the rows `top` up to (not including) `end`. */
  private inLine(buffer: IBuffer, top: number, end: number, pattern: RegExp): Hit[] {
    const cols = this.term.cols;
    let text = "";
    for (let row = top; row < end; row++) text += buffer.getLine(row)?.translateToString(row === end - 1) ?? "";
    const spans = findSpans(text, pattern);
    if (spans.length === 0) return [];
    // String offset -> cell index; only needed when a character can take two cells or two units.
    const cells = /^[\x20-\x7e]*$/.test(text) ? null : cellIndexes(buffer, top, end, buffer.getNullCell());
    return spans.flatMap((span) => {
      const first = cells ? cells[span.start] : span.start;
      const last = cells ? cells[span.end - 1] : span.end - 1;
      return first === undefined || last === undefined ? [] : [{ row: top + Math.floor(first / cols), col: first % cols, length: last - first + 1 }];
    });
  }

  private reveal() {
    const hit = this.hits[this.at];
    if (!hit) return;
    const top = this.term.buffer.active.viewportY;
    if (hit.row < top || hit.row >= top + this.term.rows) this.term.scrollToLine(Math.max(0, hit.row - Math.floor(this.term.rows / 2)));
  }

  private view(): string {
    const { viewportY, type } = this.term.buffer.active;
    return `${type}:${viewportY}:${this.term.rows}:${this.term.cols}`;
  }

  private clear() {
    for (const d of this.decorations.splice(0)) d.dispose();
  }

  private draw() {
    this.drawn = this.view();
    this.clear();
    const cols = this.term.cols;
    const top = this.term.buffer.active.viewportY;
    const bottom = top + this.term.rows;
    this.hits.forEach((hit, i) => {
      const lastRow = hit.row + Math.floor((hit.col + hit.length - 1) / cols);
      if (lastRow < top || hit.row >= bottom) return;
      const colours = i === this.at ? COLOURS.current : COLOURS.hit;
      for (let row = hit.row, x = hit.col, left = hit.length; left > 0; row++, x = 0) {
        const width = Math.min(left, cols - x);
        left -= width;
        if (row < top || row >= bottom) continue;
        const decoration = this.term.registerDecoration({ marker: fixedMarker(row), x, width, layer: "top", ...colours });
        if (decoration) this.decorations.push(decoration);
      }
    });
  }

  private report() {
    this.onState({ current: this.at + 1, count: this.hits.length, more: this.hits.length >= MAX_HITS, invalid: false });
  }
}
