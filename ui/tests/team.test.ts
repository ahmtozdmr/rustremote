import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { age, dropBefore, hostCount, needsSpare, nodeDiff, rightIn, teamOffered, teamSummary, withExpanded, withTeam, type TeamList, type TeamNode } from "../src/team.ts";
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
  assert.deepEqual(teamSummary([list(50), list(20)]), { syncedAt: 20, problem: false, todo: 0 });
  assert.deepEqual(teamSummary([list(50), list(null, { code: "x", message: "" })]), { syncedAt: null, problem: true, todo: 0 });
});

test("team lists are offered on request, and always to whoever has one", () => {
  const none = { lists: [] };
  const one = { lists: [{} as TeamList] };
  assert.equal(teamOffered(false, null, false), false);
  assert.equal(teamOffered(false, none, false), false);
  assert.equal(teamOffered(true, none, false), true);
  assert.equal(teamOffered(false, one, false), true);
  // The lists could not be read: nobody knows, so nothing is hidden.
  assert.equal(teamOffered(false, null, true), true);
});

test("only administrators have something to do, and members may propose", () => {
  const list = (extra: Partial<TeamList>) => ({ syncedAt: 1, problem: null, isAdmin: false, role: "reader", proposals: true, requests: 2, conflicts: 1, ...extra }) as TeamList;
  assert.equal(teamSummary([list({ isAdmin: true, role: "admin" }), list({ role: "member" })])!.todo, 3);
  assert.equal(rightIn(list({ isAdmin: true, role: "admin" })), "edit");
  assert.equal(rightIn(list({ role: "member" })), "propose");
  for (const none of [list({ role: "member", proposals: false }), list({ role: "asked" }), list({}), undefined]) assert.equal(rightIn(none), null);
});

test("the only administrator is told about a spare key until there is one", () => {
  const admin = (name: string, spare = false) => ({ name, code: name, spare });
  const list = (isAdmin: boolean, ...admins: TeamList["admins"]) => ({ isAdmin, admins }) as TeamList;
  assert.equal(needsSpare(list(true, admin("A"))), true);
  assert.equal(needsSpare(list(true, admin("A"), admin("key", true))), false);
  assert.equal(needsSpare(list(true, admin("A"), admin("B"))), false);
  // Others cannot make one.
  assert.equal(needsSpare(list(false, admin("A"))), false);
});

test("hosts to delete are counted once", () => {
  assert.equal(hostCount(team, ["f", "h", "list"]), 1);
  assert.equal(hostCount(team, []), 0);
});

test("a dropped node lands in front of the next one that stays", () => {
  assert.equal(dropBefore(["a", "b", "c"], 1, ["b"]), "c");
  assert.equal(dropBefore(["a", "b", "c"], 0, ["c"]), "a");
  assert.equal(dropBefore(["a", "b", "c"], 2, ["c"]), null);
  assert.equal(dropBefore(["a", "b", "c"], null, []), null);
});

test("two versions of a host are compared field by field", () => {
  const host = (extra: Partial<TeamNode>, settings: object = {}) =>
    ({ type: "host", order: 1, name: "web", host: "10.0.0.1", settings: { protocol: "inherit", rdp_no_nla: "inherit", ...settings }, ...extra }) as TeamNode;
  const diff = nodeDiff({
    old: host({ port: 22, tags: [] }),
    new: host({ order: 7, host: "10.0.0.2", port: null, login: { kind: "domain", domain: "FIRMA" }, description: "" }, { protocol: { value: "rdp" } }),
    oldFolder: "A",
    newFolder: "",
  });
  assert.deepEqual(diff, [
    { field: "host", old: "10.0.0.1", new: "10.0.0.2" },
    { field: "port", old: 22, new: null },
    { field: "folder", old: "A", new: "" },
    { field: "login", old: null, new: { kind: "domain", domain: "FIRMA" } },
    { field: "protocol", old: null, new: "rdp" },
  ]);
  const made = nodeDiff({ old: null, new: host({}), oldFolder: "", newFolder: "" });
  assert.deepEqual(made.map((d) => d.field), ["name", "host"]);
  const gone = nodeDiff({ old: host({}), new: null, oldFolder: "A", newFolder: "" });
  assert.deepEqual(gone.map((d) => [d.field, d.new]), [["name", null], ["host", null], ["folder", null]]);
});
