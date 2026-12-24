import assert from "node:assert/strict";
import { test } from "node:test";
import { RecentOutput, unfinished } from "../src/handover.ts";

const bytes = (text: string) => new TextEncoder().encode(text);
const rest = (text: string) => new TextDecoder().decode(unfinished(bytes(text)));

test("whole output leaves nothing", () => {
  for (const text of ["", "plain", "ğüş €", "\x1b[31mred\x1b[0m", "\x1b]0;title\x07$ ", "\x1b]0;title\x1b\\$ ", "\x1bPq#0\x1b\\", "\x1b(0x\x1b(B", "\x1b7\x1b8", "\x1b[?25l"])
    assert.equal(rest(text), "", JSON.stringify(text));
});

test("a cut-off sequence is kept from its start", () => {
  for (const cut of ["\x1b", "\x1b[", "\x1b[38;5;1", "\x1b[?10", "\x1b(", "\x1b]0;tit", "\x1b]0;title\x1b", "\x1bPq#0;1"]) assert.equal(rest(`\x1b[1mtext${cut}`), cut, JSON.stringify(cut));
});

test("a new sequence or CAN ends the one before", () => {
  assert.equal(rest("\x1b[3\x1b[4"), "\x1b[4");
  assert.equal(rest("\x1b]0;x\x1b[31mred"), "");
  assert.equal(rest("\x1b[3\x18text"), "");
});

test("half a character is kept", () => {
  const euro = bytes("a€");
  assert.deepEqual([...unfinished(euro.slice(0, 2))], [0xe2]);
  assert.deepEqual([...unfinished(euro.slice(0, 3))], [0xe2, 0x82]);
  assert.deepEqual([...unfinished(euro)], []);
  assert.deepEqual([...unfinished(bytes("\x1b[1m😀").slice(0, 6))], [0xf0, 0x9f]);
});

test("a sequence cut twice is found in the last pieces", () => {
  const recent = new RecentOutput();
  for (const piece of ["old", "older", "text\x1b[3", "8;5", ";1", "9"]) recent.add(bytes(piece));
  assert.equal(new TextDecoder().decode(unfinished(recent.joined())), "\x1b[38;5;19");
  assert.equal(new TextDecoder().decode(recent.joined()), "text\x1b[38;5;19");
});
