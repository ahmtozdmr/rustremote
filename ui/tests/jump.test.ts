import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { canCheck } from "../src/hostCheck.ts";
import { jumpChoices } from "../src/jump.ts";

const node = (id: string, more: Partial<TreeNode> = {}) => ({ id, name: id, isFolder: false, protocol: "ssh", host: `${id}.example`, ...more }) as TreeNode;
const ids = (nodes: TreeNode[]) => nodes.map((one) => one.id);

test("only SSH hosts that do not lead back can be the jump server", () => {
  const nodes = [node("gate"), node("inner", { jump: "gate" }), node("deep", { jump: "inner" }), node("pc", { protocol: "rdp" }), node("dir", { isFolder: true, host: null }), node("files", { protocol: "sftp" })];
  assert.deepEqual(ids(jumpChoices(nodes, null)), ["gate", "inner", "deep", "files"]);
  assert.deepEqual(ids(jumpChoices(nodes, "inner")), ["gate", "files"]);
  assert.deepEqual(ids(jumpChoices(nodes, "pc")), ["gate", "inner", "deep", "files"]);
  // A circle that is there already ends the search.
  assert.deepEqual(ids(jumpChoices([node("a", { jump: "b" }), node("b", { jump: "a" }), node("c")], "c")), ["a", "b"]);
});

test("a team list only offers its own hosts", () => {
  const nodes = [node("mine"), node("ours", { team: "t1" }), node("theirs", { team: "t2" })];
  assert.deepEqual(ids(jumpChoices(nodes, null, "t1")), ["ours"]);
  assert.deepEqual(ids(jumpChoices(nodes, null)), ["mine", "ours", "theirs"]);
});

test("a host behind a jump server is not checked from here", () => {
  assert.equal(canCheck(node("a")), true);
  assert.equal(canCheck(node("a", { jump: "gate" })), false);
});
