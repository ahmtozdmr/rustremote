import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { age, teamSummary, withExpanded, withTeam, type TeamList } from "../src/team.ts";
import { nodeRows } from "../src/treeRows.ts";

const node = (id: string, extra: Partial<TreeNode> = {}) => ({ id, name: id, isFolder: false, expanded: false, children: [], ...extra }) as unknown as TreeNode;
const own: Tree = { roots: ["a"], nodes: [node("a")] };
const team: Tree = {
  roots: ["list"],
  nodes: [node("list", { isFolder: true, expanded: true, children: ["f"] }), node("f", { isFolder: true, children: ["h"] }), node("h")],
};

test("the lists come below the personal tree and are marked", () => {
  const all = withTeam(own, team);
  assert.deepEqual(all.roots, ["a", "list"]);
  assert.deepEqual(all.nodes.map((n) => n.team ?? null), [null, "list", "list", "list"]);
  assert.equal(withTeam(own, null), own);
  assert.equal(withTeam(own, { roots: [], nodes: [] }), own);
  // A line keeps the two apart, but not when there is nothing above it.
  const kinds = (tree: Tree) => nodeRows(tree, new Set()).map((row) => (row.kind === "node" ? row.node.id : row.kind));
  assert.deepEqual(kinds(all), ["a", "divider", "list", "f"]);
  assert.deepEqual(kinds(withTeam({ roots: [], nodes: [] }, team)), ["list", "f"]);
});

test("opening folders leaves a tree without them alone", () => {
  assert.equal(withExpanded(own, new Set(["f"]), true), own);
  assert.equal(withExpanded(team, new Set(["f"]), true).nodes[1]!.expanded, true);
});

test("age and summary of the lists", () => {
  assert.deepEqual([59, 60, 7200, 200000].map(age), [
    { unit: "minutes", n: 0 },
    { unit: "minutes", n: 1 },
    { unit: "hours", n: 2 },
    { unit: "days", n: 2 },
  ]);
  const list = (syncedAt: number | null, problem: TeamList["problem"] = null) => ({ syncedAt, problem }) as TeamList;
  assert.equal(teamSummary([]), null);
  assert.deepEqual(teamSummary([list(50), list(20)]), { syncedAt: 20, problem: false });
  assert.deepEqual(teamSummary([list(50), list(null, { code: "x", message: "" })]), { syncedAt: null, problem: true });
});
