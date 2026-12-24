import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { boardRows, timeAgo } from "../src/startPage.ts";

/** "f/" is a folder, everything else a host; children are given as nested lists. */
type Spec = string | [string, ...Spec[]];
function tree(...specs: Spec[]): Tree {
  const nodes: TreeNode[] = [];
  const add = (spec: Spec, parent: string | null): string => {
    const [id, ...children] = typeof spec === "string" ? [spec] : spec;
    const isFolder = typeof spec !== "string";
    const node = { id, name: id, parent, isFolder, children: [], host: isFolder || id === "empty" ? null : `${id}.example` } as unknown as TreeNode;
    nodes.push(node);
    node.children = children.map((c) => add(c, id));
    return id;
  };
  return { roots: specs.map((s) => add(s, null)), nodes } as Tree;
}
const names = (t: Tree, max?: number) => boardRows(t, max).map((r) => [r.folder?.id ?? null, r.hosts.map((h) => h.id).join()]);

test("the board lists folders with hosts of their own, loose hosts last", () => {
  const t = tree("x", ["a", ["b", "h1", "h2"], "h3"], ["none"], ["c", "empty"]);
  assert.deepEqual(names(t), [["a", "h3"], ["b", "h1,h2"], [null, "x"]]);
});

test("with too many folders the board falls back to the top level", () => {
  const t = tree(["a", ["b", "h1"], ["c", "h2", ["d", "h3"]]], ["e", "h4"], ["none"]);
  assert.equal(names(t, 4).length, 4);
  assert.deepEqual(names(t, 3), [["a", "h1,h2,h3"], ["e", "h4"]]);
});

test("an empty tree has no rows", () => assert.deepEqual(names(tree()), []));

test("times are told in the largest whole unit", () => {
  const now = Date.UTC(2026, 11, 24, 12);
  const ago = (ms: number) => timeAgo(now - ms, now, "en");
  assert.equal(ago(20_000), "now");
  assert.equal(ago(-60_000), "now");
  assert.equal(ago(12 * 60_000), "12 min. ago");
  assert.equal(ago(3.9 * 3_600_000), "3 hr. ago");
  assert.equal(ago(30 * 3_600_000), "yesterday");
  assert.equal(ago(5 * 86_400_000), "5 days ago");
});
