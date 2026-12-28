import assert from "node:assert/strict";
import { test } from "node:test";
import { chooseCopy, createCopies, type CopyInfo } from "../src/fileCopies.ts";

const info = (tab: string, more: Partial<CopyInfo> = {}): CopyInfo => ({ tab, kind: "rdp", label: "a.iso", arrow: "\u2193", files: null, transferred: 0, total: 1000, ...more });

test("a copy that takes a moment is shown, then its result, then nothing", () => {
  const copies = createCopies();
  copies.start("a", info("one"), 0);
  assert.equal(chooseCopy(copies.list(), 100), null);
  copies.progress("a", { transferred: 500 }, 1000);
  assert.equal(chooseCopy(copies.list(), 1000)?.copy.transferred, 500);
  copies.end("a", "done", 2000);
  assert.equal(chooseCopy(copies.list(), 2000)?.copy.state, "done");
  copies.tick(10_000);
  assert.equal(copies.list().length, 1);
  copies.tick(17_000);
  assert.equal(copies.list().length, 0);
});

test("files ready to paste stay until something else is copied", () => {
  const copies = createCopies();
  copies.start("a", info("one"), 0);
  copies.end("a", "ready", 50);
  copies.tick(3_600_000);
  assert.equal(chooseCopy(copies.list(), 3_600_000)?.copy.state, "ready");
  copies.gone("two");
  assert.equal(copies.list().length, 1);
  copies.offer("b", info("two"), 3_600_001);
  assert.deepEqual(copies.list().map((c) => c.id), ["b"]);
  copies.gone("two");
  assert.equal(copies.list().length, 0);
});

test("a running copy comes before everything that waits", () => {
  const copies = createCopies();
  copies.offer("a", info("one"), 0);
  copies.start("b", info("two", { kind: "sftp" }), 0);
  copies.start("c", info("three"), 0);
  const shown = chooseCopy(copies.list(), 1000);
  assert.equal(shown?.copy.id, "c");
  assert.equal(shown?.more, 1);
  copies.gone("one");
  assert.equal(copies.list().length, 2, "running copies are not touched");
});

test("the result of a paste is shown for a while, then the files that can be pasted again", () => {
  const copies = createCopies();
  copies.offer("a", info("one"), 0);
  copies.start("b", info("two"), 1000);
  copies.end("b", "done", 3000);
  assert.equal(chooseCopy(copies.list(), 3000)?.copy.id, "b");
  copies.tick(20_000);
  assert.equal(chooseCopy(copies.list(), 20_000)?.copy.id, "a");
  copies.start("b", info("two"), 21_000);
  copies.end("b", "done", 22_000);
  copies.offer("a", info("one"), 23_000);
  assert.equal(chooseCopy(copies.list(), 23_000)?.copy.id, "a", "a new copy is newer than the last result");
});

test("late news of a closed tab do not bring its copy back", () => {
  const copies = createCopies();
  copies.start("a", info("one", { kind: "sftp" }), 0);
  copies.start("b", info("one"), 0);
  copies.drop("one", "sftp");
  copies.progress("a", { transferred: 5 }, 100);
  copies.end("a", "done", 200);
  assert.deepEqual(copies.list().map((c) => c.id), ["b"]);
});

test("a copy that waits is shown when nothing runs, and the others are counted", () => {
  const copies = createCopies();
  copies.start("a", info("one"), 0);
  copies.start("b", info("one"), 0);
  copies.start("c", info("one"), 0);
  copies.hold("a", "paused", 1);
  copies.hold("c", "queued", 1);
  assert.deepEqual([chooseCopy(copies.list(), 1000)?.copy.id, chooseCopy(copies.list(), 1000)?.more], ["b", 2]);
  copies.end("b", "done", 1000);
  assert.deepEqual([chooseCopy(copies.list(), 1000)?.copy.id, chooseCopy(copies.list(), 1000)?.more], ["a", 1]);
  copies.remove("a");
  // One that only waits for its turn says nothing.
  assert.equal(chooseCopy(copies.list(), 1000)?.copy.id, "b");
});
