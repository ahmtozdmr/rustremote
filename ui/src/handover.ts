// A running terminal moves from one window to another: its screen as text, and
// what a new terminal needs to go on where the old one stopped. Type-only
// imports: also run by `npm --prefix ui test`.
import type { IDisposable, Terminal } from "@xterm/xterm";
import type { SavedWatch, WatchState } from "./deviceWatch";

export interface Handover {
  sessionId: string;
  /** The shell has ended; only its output moves. */
  ended: boolean;
  /** Scrollback, screen, cursor and modes, to be written to a terminal of this size. */
  screen: string;
  cols: number;
  rows: number;
  /** Last output bytes that are not a whole character or sequence yet. */
  rest: number[];
  /** Zoomed font size; null = the one of the settings. */
  fontSize: number | null;
  /** How the SSH server names itself. */
  serverId: string;
  /** Countdowns and changes that are not final yet. */
  watch: SavedWatch | null;
}

/** A session whose window is gone: it goes on, the output so far is lost. */
export const bareHandover = (sessionId: string, ended: boolean, watch: WatchState): Handover => ({
  sessionId,
  ended,
  screen: "",
  cols: 0,
  rows: 0,
  rest: [],
  fontSize: null,
  serverId: "",
  watch: { devices: [], command: null, kept: watch },
});

const ESC = 0x1b;
const BEL = 0x07;

/** Length of the UTF-8 character that starts with this byte; 0 for a byte in the middle of one. */
function charLength(byte: number): number {
  if (byte < 0x80) return 1;
  if (byte < 0xc0) return 0;
  return byte < 0xe0 ? 2 : byte < 0xf0 ? 3 : 4;
}

/** Where the character starts that `bytes` ends in the middle of; `bytes.length` if there is none. */
function cutCharacter(bytes: Uint8Array): number {
  for (let i = bytes.length - 1; i >= Math.max(0, bytes.length - 3); i--) {
    const length = charLength(bytes[i]!);
    if (length > 0) return i + length > bytes.length ? i : bytes.length;
  }
  return bytes.length;
}

/**
 * End of `bytes` that a terminal is still waiting to understand: half a character,
 * or a control sequence whose last byte has not come yet.
 */
export function unfinished(bytes: Uint8Array): Uint8Array {
  /** Start of the sequence being read; -1 = plain text. */
  let start = -1;
  let kind: "escape" | "csi" | "osc" | "string" = "escape";
  for (let i = bytes.indexOf(ESC); i >= 0 && i < bytes.length; i++) {
    const byte = bytes[i]!;
    const inString = start >= 0 && (kind === "osc" || kind === "string");
    if (byte === ESC) {
      // Inside a string it may begin the end mark (ESC \).
      if (inString && (i + 1 === bytes.length || bytes[i + 1] === 0x5c)) {
        if (i + 1 < bytes.length) {
          start = -1;
          i++;
        }
      } else {
        start = i;
        kind = "escape";
      }
    } else if (start < 0) {
      const next = bytes.indexOf(ESC, i);
      if (next < 0) break;
      i = next - 1;
    } else if (byte === 0x18 || byte === 0x1a) start = -1;
    else if (kind === "escape") {
      if (byte === 0x5b) kind = "csi";
      else if (byte === 0x5d) kind = "osc";
      else if (byte === 0x50 || byte === 0x58 || byte === 0x5e || byte === 0x5f) kind = "string";
      else if (byte >= 0x30) start = -1;
    } else if (kind === "csi") {
      if (byte >= 0x40) start = -1;
    } else if (kind === "osc" && byte === BEL) start = -1;
  }
  return bytes.slice(start >= 0 ? start : cutCharacter(bytes));
}

/** Output pieces kept for {@link unfinished}; a sequence is hardly ever cut more often. */
const PIECES = 4;

/** The last pieces of the output, joined. */
export class RecentOutput {
  private pieces: Uint8Array[] = [];

  add(piece: Uint8Array) {
    this.pieces.push(piece);
    if (this.pieces.length > PIECES) this.pieces.shift();
  }

  joined(): Uint8Array {
    const all = new Uint8Array(this.pieces.reduce((n, piece) => n + piece.length, 0));
    let at = 0;
    for (const piece of this.pieces) {
      all.set(piece, at);
      at += piece.length;
    }
    return all;
  }
}

/** Private modes the serialize addon leaves out, with the state of a new terminal. */
const MODES = new Map([
  [25, true], // cursor visible
  [1006, false], // mouse reports as text (SGR)
  [1016, false], // the same in pixels
]);

/**
 * Remembers the modes a program switched on that cannot be read from the terminal.
 * `restore()` gives the sequences that switch them on in a new one.
 */
export function trackModes(term: Terminal): IDisposable & { restore: () => string } {
  const changed = new Map<number, boolean>();
  let cursorStyle = 0;
  const forget = () => {
    changed.clear();
    cursorStyle = 0;
    return false;
  };
  const set = (on: boolean) => (params: (number | number[])[]) => {
    for (const mode of params) {
      if (typeof mode !== "number" || !MODES.has(mode)) continue;
      if (MODES.get(mode) === on) changed.delete(mode);
      else changed.set(mode, on);
    }
    return false;
  };
  const handlers = [
    term.parser.registerCsiHandler({ prefix: "?", final: "h" }, set(true)),
    term.parser.registerCsiHandler({ prefix: "?", final: "l" }, set(false)),
    term.parser.registerCsiHandler({ intermediates: " ", final: "q" }, ([style]) => {
      cursorStyle = typeof style === "number" ? style : 0;
      return false;
    }),
    term.parser.registerCsiHandler({ intermediates: "!", final: "p" }, forget),
    term.parser.registerEscHandler({ final: "c" }, forget),
  ];
  return {
    restore: () => [...changed].map(([mode, on]) => `\x1b[?${mode}${on ? "h" : "l"}`).join("") + (cursorStyle ? `\x1b[${cursorStyle} q` : ""),
    dispose: () => handlers.forEach((handler) => handler.dispose()),
  };
}

const written = (term: Terminal, data: string | Uint8Array) => new Promise<void>((resolve) => term.write(data, resolve));

/** Draw a handed-over screen on a new terminal. The caller fits it to its window afterwards. */
export async function drawHandover(term: Terminal, { screen, cols, rows, rest }: Handover): Promise<void> {
  if (cols > 0 && rows > 0) term.resize(cols, rows);
  await written(term, screen);
  if (rest.length > 0) await written(term, new Uint8Array(rest));
  term.scrollToBottom();
}
