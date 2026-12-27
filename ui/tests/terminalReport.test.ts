import assert from "node:assert/strict";
import { test } from "node:test";
import { isReport } from "../src/terminalReport.ts";

test("answers of the terminal are told from keys", () => {
  for (const answer of ["\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b[0n", "\x1b[12;40R", "\x1b[?12;40R", "\x1b[?2004;1$y", "\x1b[8;24;80t", "\x1b[I", "\x1b[O", "\x1b]11;rgb:0000/0000/0000\x1b\\", "\x1bP1$r0m\x1b\\"]) assert.ok(isReport(answer), JSON.stringify(answer));
  for (const key of ["a", "\r", "\x03", "\x1b", "\x1b[A", "\x1bOP", "\x1b[15~", "\x1b[1;5C", "\x1b[<0;3;4M", "\x1b[200~ls\x1b[201~", "\x1b]"]) assert.ok(!isReport(key), JSON.stringify(key));
});
