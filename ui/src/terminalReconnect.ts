// A terminal keeps its output when its tab connects again. Type-only imports:
// also run by `npm --prefix ui test`.
import type { Terminal } from "@xterm/xterm";

/** Ends whatever the old session left on: a cut-off sequence, a full-screen program, modes, colours. */
const LEAVE = [
  "\x18\x1b\\", // cancel an unfinished sequence
  "\x1b[?1049l", // back from the alternate screen
  "\x1b[!p", // cursor, scroll region, attributes, character set, input modes
  "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l", // mouse reports
  "\x1b[?7h\x1b[0 q", // wrap lines, cursor shape from the settings
  "\x1b]104\x07\x1b]110\x07\x1b]111\x07\x1b]112\x07", // colours changed by a program
].join("");

/** Resolves once the terminal is ready for a new session, with the cursor below the old output. */
export function leaveOldSession(term: Terminal): Promise<void> {
  return new Promise((resolve) => {
    // As bytes: half a character at the end of the old output is dropped too.
    term.write(new TextEncoder().encode(LEAVE), () => {
      const buffer = term.buffer.active;
      let row = term.rows;
      while (row > 0 && !buffer.getLine(buffer.baseY + row - 1)?.translateToString(true)) row--;
      term.write(row > 0 ? `\x1b[${row};1H\r\n` : "\x1b[H", resolve);
      term.scrollToBottom();
    });
  });
}

/**
 * The new session starts below `line`. Windows servers and some devices clear the
 * screen first: that scrolls it up here, so the old output is kept. Clearing works
 * as usual again after the returned function is called.
 */
export function continueBelow(term: Terminal, line: string): () => void {
  term.options.scrollOnEraseInDisplay = true;
  term.writeln(line);
  term.scrollToBottom();
  return () => {
    term.options.scrollOnEraseInDisplay = false;
  };
}
