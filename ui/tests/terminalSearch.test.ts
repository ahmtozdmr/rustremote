import assert from "node:assert/strict";
import { test } from "node:test";
import { findSpans, nextHit, sameHit, searchPattern, MAX_LINE } from "../src/terminalSearch.ts";

const plain = { caseSensitive: false, regex: false };
const found = (line: string, query: string, options = plain) => {
  const pattern = searchPattern(query, options);
  return pattern && findSpans(line, pattern).map((s) => line.slice(s.start, s.end));
};

test("plain text is not a pattern", () => {
  assert.deepEqual(found("eth0.10 eth0x10 ETH0.10", "eth0.10"), ["eth0.10", "ETH0.10"]);
  assert.deepEqual(found("a [x] (y) C:\\dir $1", "[x] (y) c:\\dir $1"), ["[x] (y) C:\\dir $1"]);
  assert.deepEqual(found("Error error", "Error", { ...plain, caseSensitive: true }), ["Error"]);
  assert.equal(searchPattern("", plain), null);
});

test("regular expressions", () => {
  const regex = { ...plain, regex: true };
  assert.deepEqual(found("192.0.2.5 up, 192.0.2.77 down", "\\d+(\\.\\d+){3}", regex), ["192.0.2.5", "192.0.2.77"]);
  assert.equal(searchPattern("(", regex), null);
  assert.deepEqual(found("a-b", "a\\-b", regex), ["a-b"], "an escape the strict syntax refuses");
  // Matches of nothing do not count and do not hang.
  assert.deepEqual(found("bab", "a*", regex), ["a"]);
  assert.deepEqual(found("\u00e7a\u011fr\u0131 \u{1f600}x", ".x", regex), ["\u{1f600}x"]);
});

test("the end of a very long line is left out", () => {
  assert.deepEqual(found("x".repeat(MAX_LINE) + "needle", "needle"), []);
});

test("both directions go round", () => {
  const hits = [
    { row: 1, col: 0 },
    { row: 1, col: 9 },
    { row: 5, col: 2 },
  ];
  const at = (row: number, col: number, up: boolean) => nextHit(hits, { row, col }, up);
  assert.deepEqual([at(9, 0, true), at(5, 2, true), at(1, 9, true), at(1, 0, true)], [2, 1, 0, 2]);
  assert.deepEqual([at(0, 0, false), at(1, 0, false), at(1, 9, false), at(5, 2, false)], [0, 1, 2, 0]);
  assert.equal(nextHit([], { row: 0, col: 0 }, true), -1);
});

test("the current hit stays after new output", () => {
  const hits = [
    { row: 1, col: 0 },
    { row: 5, col: 2 },
  ];
  assert.equal(sameHit(hits, { row: 5, col: 2 }), 1);
  assert.equal(sameHit(hits, { row: 2, col: 0 }), 1);
  assert.equal(sameHit(hits, { row: 9, col: 0 }), 1);
  assert.equal(sameHit([], { row: 9, col: 0 }), -1);
});
