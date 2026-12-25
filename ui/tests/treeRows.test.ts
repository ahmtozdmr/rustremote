import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { nodeRows, ROW_HEIGHT, rowOffsets, rowsBetween, scrollToShow, TALL_HOST_HEIGHT, type TreeRow } from "../src/treeRows.ts";

const node = (id: string, extra: Partial<TreeNode> = {}) => ({ id, name: id, isFolder: false, expanded: false, children: [], ...extra }) as unknown as TreeNode;

test("rows follow the open folders", () => {
  const tree: Tree = {
    roots: ["f", "g", "x"],
    nodes: [
      node("f", { isFolder: true, expanded: true, children: ["a", "sub"] }),
      node("sub", { isFolder: true, expanded: true, children: ["b"] }),
      node("g", { isFolder: true, children: ["hidden"] }),
      ...["a", "b", "x", "hidden"].map((id) => node(id)),
    ],
  };
  const rows = nodeRows(tree, new Set(["sub"])).map((r) => (r.kind === "node" ? `${r.node.id}${r.depth}${r.inside ? "+" : ""}` : r.kind));
  assert.deepEqual(rows, ["f0", "a1", "sub1", "b2+", "g0", "x0"]);
});

test("hosts with two lines take more room, folders and the rows above the tree do not", () => {
  const rows: TreeRow[] = [
    { kind: "quick", owner: "favorites", node: node("a"), depth: 0 },
    { kind: "node", node: node("f", { isFolder: true }), depth: 0, inside: false },
    { kind: "node", node: node("a"), depth: 1, inside: false },
  ];
  assert.deepEqual(rowOffsets(rows, true), [0, 24, 24 + ROW_HEIGHT.node, 24 + ROW_HEIGHT.node + TALL_HOST_HEIGHT]);
});

test("only rows that touch the visible area are drawn", () => {
  const rows: TreeRow[] = [{ kind: "gap" }, ...Array.from({ length: 5000 }, (_, i): TreeRow => ({ kind: "node", node: node(String(i)), depth: 0, inside: false }))];
  const offsets = rowOffsets(rows);
  assert.equal(offsets.at(-1), 4 + 5000 * ROW_HEIGHT.node);
  assert.deepEqual(rowsBetween(offsets, -100, 30), { first: 0, end: 2 });
  assert.deepEqual(rowsBetween(offsets, 4, 32), { first: 1, end: 2 }, "touching edges do not count");
  const { first, end } = rowsBetween(offsets, 70000, 70600);
  assert.ok(offsets[first]! <= 70000 && offsets[first + 1]! > 70000 && offsets[end]! >= 70600 && end - first < 24);
  // Scrolled further than the list is long, as after closing a folder.
  assert.deepEqual(rowsBetween(offsets, 999999, 1000600), { first: 5001, end: 5001 });
  assert.deepEqual(rowsBetween([0], 0, 600), { first: 0, end: 0 });
});

test("a row that is on the screen stays where it is, any other comes to the middle", () => {
  assert.equal(scrollToShow(100, 128, 80, 600), 80);
  assert.equal(scrollToShow(80, 108, 80, 600), 80, "right at the upper edge");
  assert.equal(scrollToShow(70, 98, 80, 600), 0, "cut off, near the start of the list");
  assert.equal(scrollToShow(70000, 70028, 0, 600), 69714);
  assert.equal(scrollToShow(1000, 1028, 69714, 600), 714);
});
