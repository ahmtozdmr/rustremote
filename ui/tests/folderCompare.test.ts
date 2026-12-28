import assert from "node:assert/strict";
import { test } from "node:test";
import type { FileEntry } from "../src/fileList.ts";
import { compareFolders, pairKey, toCopy } from "../src/folderCompare.ts";

const file = (side: string, name: string, size: number, date: number | null = 100, more: Partial<FileEntry> = {}): FileEntry =>
  ({ name, path: `${side}/${name}`, size, modified_unix: date, is_dir: false, is_symlink: false, permissions: null, ...more });
const plain = { nameOf: (name: string) => name, ignoresCase: false };

test("tells what is missing, different, equal, and where only the date differs", () => {
  const left = [file("l", "gone", 1), file("l", "size", 1), file("l", "date", 5, 100), file("l", "equal", 5, 100), file("l", "empty", 0, 1), file("l", "sub", 0, 1, { is_dir: true })];
  const right = [file("r", "new", 1), file("r", "size", 2), file("r", "date", 5, 900), file("r", "equal", 5, 102), file("r", "empty", 0, 9), file("r", "sub", 0, 7, { is_dir: true })];
  const seen = compareFolders(left, right, plain, new Map());
  assert.deepEqual(Object.fromEntries(seen.left), { "l/size": "different", "l/date": "date", "l/equal": "same", "l/empty": "same", "l/gone": "only" });
  assert.deepEqual(seen.counts, { left: 1, right: 1, different: 1, date: 1, same: 2 });
  assert.deepEqual(seen.open.map((pair) => pair.left.name), ["date", "equal"]);
  assert.deepEqual([toCopy(seen.left), toCopy(seen.right)], [["l/size", "l/gone"], ["r/new", "r/size"]]);
  assert.equal(seen.partner.get("r/sub")?.path, "l/sub");
});

test("the content decides once it is known, until a file changes", () => {
  const left = file("l", "a", 5, 100);
  const right = file("r", "a", 5, 900);
  const key = pairKey({ left, right });
  assert.equal(compareFolders([left], [right], plain, new Map([[key, true]])).counts.same, 1);
  const other = compareFolders([left], [right], plain, new Map([[key, false]]));
  assert.deepEqual([other.counts.different, other.open.length], [1, 0]);
  assert.equal(compareFolders([left], [{ ...right, modified_unix: 901 }], plain, new Map([[key, true]])).counts.date, 1);
});

test("names are compared as they are written on this computer", () => {
  const names = { nameOf: (name: string) => name.replace(":", "%3A"), ignoresCase: true };
  const seen = compareFolders([file("l", "A%3Ab", 1), file("l", "README", 1)], [file("r", "a:b", 1), file("r", "readme", 1), file("r", "Readme", 1)], names, new Map());
  assert.deepEqual([seen.counts.same, seen.counts.right, seen.counts.left], [2, 1, 0]);
});

test("a file against a folder differs, links are left out", () => {
  const seen = compareFolders([file("l", "a", 0, 1, { is_dir: true }), file("l", "b", 3)], [file("r", "a", 0), file("r", "b", 9, 1, { is_symlink: true })], plain, new Map());
  assert.deepEqual([seen.counts.different, seen.left.has("l/b")], [1, false]);
});
