import assert from "node:assert/strict";
import { test } from "node:test";
import xterm from "@xterm/xterm";
import { continueBelow, leaveOldSession } from "../src/terminalReconnect.ts";

type Terminal = InstanceType<typeof xterm.Terminal>;

const open = (rows = 6) => new xterm.Terminal({ allowProposedApi: true, cols: 40, rows, scrollback: 100 });
const write = (term: Terminal, data: string | Uint8Array) => new Promise<void>((done) => term.write(data, done));
const lines = (term: Terminal) => {
  const buffer = term.buffer.active;
  const all = Array.from({ length: buffer.length }, (_, i) => buffer.getLine(i)!.translateToString(true));
  while (all.at(-1) === "") all.pop();
  return all;
};
async function reconnect(term: Terminal) {
  await leaveOldSession(term);
  const stop = continueBelow(term, "again");
  await write(term, "");
  return stop;
}

test("the output of the old session stays above the line", async () => {
  const term = open();
  await write(term, "one\r\ntwo\r\n$ ");
  await reconnect(term);
  await write(term, "new");
  assert.deepEqual(lines(term), ["one", "two", "$ ", "again", "new"]);
});

test("lines below the cursor are not overwritten", async () => {
  const term = open();
  await write(term, "a\r\nb\r\nc\x1b[1;1H");
  await reconnect(term);
  assert.deepEqual(lines(term), ["a", "b", "c", "again"]);
});

test("a full screen scrolls up instead of losing a line", async () => {
  const term = open(3);
  await write(term, "1\r\n2\r\n3");
  await reconnect(term);
  await write(term, "4");
  assert.deepEqual(lines(term), ["1", "2", "3", "again", "4"]);
});

test("a program that was open is left and its modes end with it", async () => {
  const term = open();
  await write(term, "shell\r\n\x1b[?1049h\x1b[?1h\x1b[?2004h\x1b[?1003h\x1b[?25l\x1b[31;7m\x1b[2;3rvim");
  assert.equal(term.modes.mouseTrackingMode, "any");
  await reconnect(term);
  await write(term, "x");
  assert.equal(term.buffer.active.type, "normal");
  assert.deepEqual(lines(term), ["shell", "again", "x"]);
  assert.equal(term.modes.applicationCursorKeysMode, false);
  assert.equal(term.modes.bracketedPasteMode, false);
  assert.equal(term.modes.mouseTrackingMode, "none");
  const cell = term.buffer.active.getLine(2)!.getCell(0)!;
  assert.equal(!cell.isInverse() && cell.isFgDefault(), true);
});

test("a sequence or character cut off by the drop does not eat the new output", async () => {
  for (const cut of ["\x1b]0;tit", "\x1bPq", "\x1b[3"]) {
    const term = open();
    await write(term, `old\r\n${cut}`);
    await reconnect(term);
    assert.deepEqual(lines(term), ["old", "again"], JSON.stringify(cut));
  }
  const term = open();
  await write(term, new Uint8Array([0x6f, 0x6c, 0x64, 0xc5]));
  await reconnect(term);
  await write(term, new TextEncoder().encode("ş"));
  assert.deepEqual(lines(term), ["old", "again", "ş"]);
});

test("a server that clears the screen at the start does not clear the history", async () => {
  const term = open();
  await write(term, "old\r\n");
  const stop = await reconnect(term);
  await write(term, "\x1b[2J\x1b[Hnew");
  assert.deepEqual(lines(term), ["old", "again", "new"]);
  // Later on, clearing works as before.
  stop();
  await write(term, "\x1b[2J\x1b[Hlast");
  assert.deepEqual(lines(term), ["old", "again", "last"]);
});
