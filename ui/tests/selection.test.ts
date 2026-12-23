import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { covers, folderChoices, hostsOf, pick, rangeOf, single, tally } from "../src/selection.ts";

/** a, [site: b, [rack (closed): c, d], e], f */
const tree = (() => {
  const nodes: TreeNode[] = [];
  const add = (id: string, parent: string | null, children?: string[], expanded = true) =>
    nodes.push({
      id, parent, name: id, isFolder: !!children, children: children ?? [], host: children ? null : id, port: null, protocol: "ssh",
      username: null, hasCredential: false, sftpBadge: false, expanded, icon: null, isFavorite: false, panel: null,
    });
  add("a", null);
  add("site", null, ["b", "rack", "e"]);
  add("b", "site");
  add("rack", "site", ["c", "d"], false);
  add("c", "rack");
  add("d", "rack");
  add("e", "site");
  add("f", null);
  return { roots: ["a", "site", "f"], nodes } as Tree;
})();
const names = (ids: string[]) => hostsOf(tree, ids).map((n) => n.id).join("");

test("a range takes the rows on the screen in both directions", () => {
  assert.deepEqual(rangeOf(tree, "b", "e"), ["b", "rack", "e"]);
  assert.deepEqual(rangeOf(tree, "e", "b"), ["b", "rack", "e"]);
  assert.deepEqual(rangeOf(tree, "a", "f"), ["a", "site", "b", "rack", "e", "f"]);
  assert.deepEqual(rangeOf(tree, "b", "b"), ["b"]);
  // The first row is gone (deleted, or in a folder closed since).
  assert.deepEqual(rangeOf(tree, "c", "e"), ["e"]);
});

test("an open folder that goes on below the range is not selected", () => {
  assert.deepEqual(rangeOf(tree, "a", "b"), ["a", "b"]);
  assert.deepEqual(rangeOf(tree, "site", "rack"), ["b", "rack"]);
  assert.equal(names(rangeOf(tree, "a", "b")), "ab");
});

test("a folder stands for all hosts in it, each counted once", () => {
  assert.equal(names(["rack"]), "cd");
  assert.equal(names(["d", "f", "site"]), "bcdef");
  assert.equal(names(["gone"]), "");
  assert.equal(covers(tree, new Set(["site"]), "d"), true);
  assert.equal(covers(tree, new Set(["rack"]), "b"), false);
});

test("the most frequent value comes first", () => {
  assert.deepEqual(tally(["root", "admin", "", "root", ""]), [
    { value: "", count: 2 },
    { value: "root", count: 2 },
    { value: "admin", count: 1 },
  ]);
});

test("Ctrl adds and removes rows, Shift selects up to the row", () => {
  const ctrl = { add: true, range: false };
  const shift = { add: false, range: true };
  const at = (s: { picked: ReadonlySet<string> }) => [...s.picked].join();
  const two = pick(tree, single("b"), "e", ctrl);
  assert.equal(at(two), "b,e");
  assert.equal(two.id, "e");
  // Back to one row: that one is simply selected again.
  assert.deepEqual(pick(tree, two, "e", ctrl), { ...single("b"), anchor: "e" });
  assert.deepEqual(pick(tree, single("b"), "b", ctrl), { ...single(null), anchor: "b" });
  // A range starts at the last row clicked without Shift and replaces the selection.
  const range = pick(tree, two, "f", shift);
  assert.equal(at(range), "e,f");
  assert.equal(at(pick(tree, range, "b", shift)), "b,rack,e");
  assert.equal(at(pick(tree, range, "b", { add: true, range: true })), "e,f,b,rack");
  // Nothing selected yet.
  assert.equal(pick(tree, single(null), "a", shift).id, "a");
});

test("a folder is not offered as a place for itself", () => {
  const names = (skip: string[]) => folderChoices(tree, new Set(skip)).map((f) => f.id);
  assert.deepEqual(names([]), ["site", "rack"]);
  assert.deepEqual(names(["rack", "a"]), ["site"]);
  assert.deepEqual(names(["site"]), []);
});
