import assert from "node:assert/strict";
import { test } from "node:test";
import { addEvent, deviceCommands, isAwkward, NO_ACTIVITY } from "../src/tftp.ts";

test("a transfer goes from started to finished", () => {
  let now = addEvent(NO_ACTIVITY, { type: "started", id: 1, file: "a.bin", size: 100 });
  now = addEvent(now, { type: "progress", id: 1, sent: 40 });
  assert.equal(now.transfers[0]!.sent, 40);
  now = addEvent(now, { type: "finished", id: 1, ms: 5 });
  assert.deepEqual(now.transfers[0], { id: 1, file: "a.bin", size: 100, sent: 100, end: { ok: true, ms: 5 } });
});

test("a failed transfer keeps how far it came", () => {
  let now = addEvent(NO_ACTIVITY, { type: "started", id: 1, file: "a.bin", size: 100 });
  now = addEvent(addEvent(now, { type: "progress", id: 1, sent: 40 }), { type: "failed", id: 1, reason: "no_answer", detail: null });
  assert.equal(now.transfers[0]!.sent, 40);
  assert.deepEqual(now.transfers[0]!.end, { ok: false, reason: "no_answer", detail: null });
});

test("repeated refusals are counted, not listed again", () => {
  let now = NO_ACTIVITY;
  for (const address of ["10.0.0.7", "10.0.0.8", "10.0.0.7"]) now = addEvent(now, { type: "stranger", address });
  assert.deepEqual(now.refusals.map((r) => [r.what, r.n]), [["10.0.0.7", 2], ["10.0.0.8", 1]]);
  assert.equal(addEvent(now, { type: "write_refused", file: "x" }).refusals[0]!.kind, "write_refused");
});

test("commands name the address and the file", () => {
  for (const { command } of deviceCommands("10.0.0.5", "sw.cc")) {
    assert.ok(command.includes("10.0.0.5") && command.includes("sw.cc"), command);
  }
});

test("names that a device command line does not take", () => {
  assert.equal(isAwkward("c2960x-15.2.bin"), false);
  for (const name of ["a b.bin", "s\u00fcr\u00fcm.bin", "a?.bin", 'a"b']) assert.equal(isAwkward(name), true, name);
});
