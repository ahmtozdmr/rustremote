import assert from "node:assert/strict";
import { test } from "node:test";
import { all, click, keep, move, NOTHING, only, sortFiles, type FileEntry } from "../src/fileList.ts";

const order = ["a", "b", "c", "d", "e"];
const plain = { add: false, range: false };
const ctrl = { add: true, range: false };
const shift = { add: false, range: true };
const list = (picked: { paths: ReadonlySet<string> }) => order.filter((p) => picked.paths.has(p)).join("");

test("click, ctrl and shift select as in Explorer", () => {
  let now = click(order, NOTHING, "b", plain);
  now = click(order, now, "d", shift);
  assert.equal(list(now), "bcd");
  now = click(order, now, "a", shift);
  assert.equal(list(now), "ab");
  now = click(order, now, "e", ctrl);
  assert.equal(list(now), "abe");
  now = click(order, now, "b", ctrl);
  assert.equal(list(now), "ae");
  now = click(order, now, "c", { add: true, range: true });
  assert.equal(list(now), "abce");
  assert.equal(list(click(order, now, "d", plain)), "d");
  assert.equal(list(click(order, NOTHING, "c", shift)), "c");
});

test("the keyboard moves and extends within the list", () => {
  let now = move(order, NOTHING, 1, false);
  assert.equal(list(now), "a");
  now = move(order, now, 2, true);
  assert.equal(list(now), "abc");
  now = move(order, now, -1, true);
  assert.equal(list(now), "ab");
  assert.equal(list(move(order, now, Infinity, false)), "e");
  assert.equal(list(move(order, only("e"), 1, false)), "e");
  assert.equal(move([], now, 1, false), NOTHING);
});

test("after a reload only entries that are still there stay selected", () => {
  const now = keep(["a", "c"], all(order, only("b")));
  assert.equal(list(now), "ac");
  assert.equal(now.focus, null);
});

test("folders stay first in every order", () => {
  const entry = (name: string, size: number, date: number, is_dir = false): FileEntry => ({ name, path: name, size, modified_unix: date, is_dir, is_symlink: false, permissions: null });
  const files = [entry("log10", 5, 1), entry("log9", 5, 3), entry("z", 0, 2, true), entry("B", 9, 2)];
  const names = (key: "name" | "size" | "date", down: boolean) => sortFiles(files, key, down).map((e) => e.name).join();
  assert.equal(names("name", false), "z,B,log9,log10");
  assert.equal(names("name", true), "z,log10,log9,B");
  assert.equal(names("size", true), "z,B,log9,log10");
  assert.equal(names("date", false), "z,log10,B,log9");
});
