import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { firstScope, pathOf, scopeHosts, scopesOf } from "../src/siteScope.ts";

const node = (id: string, parent: string | null = null, children?: string[]): TreeNode => ({ id, name: id, parent, isFolder: !!children, children: children ?? [], host: "10.0.0.1", protocol: "ssh" }) as unknown as TreeNode;
const nodes = [
  node("Ankara", null, ["Sunucular", "Switchler"]), node("Sunucular", "Ankara", ["web1", "web2"]), node("web1", "Sunucular"), node("web2", "Sunucular"),
  node("Switchler", "Ankara", ["sw1", "sw2"]), node("sw1", "Switchler"), node("sw2", "Switchler"),
  node("Almaty", null, ["kz-sw"]), node("kz-sw", "Almaty"), node("Yeni", null, ["n1"]), node("n1", "Yeni"),
];
const tree = { roots: ["Ankara", "Almaty", "Yeni"], nodes } as Tree;
const devices = ["sw1", "sw2", "kz-sw"];

test("a host in Ankara starts with the devices of Ankara", () => {
  const scopes = scopesOf(tree, devices, "web1");
  assert.deepEqual(scopes.around, [{ id: "Ankara", label: "Ankara", count: 2 }]);
  assert.deepEqual(scopes.others.map((s) => s.label), ["Almaty", "Ankara / Switchler"]);
  assert.equal(scopes.all, 3);
  assert.equal(firstScope(scopes, "web1", null), "Ankara");
  // The folder of another site that was used the last time does not count here.
  assert.equal(firstScope(scopes, "web1", "Almaty"), "Ankara");
});

test("the nearest folder first, a wider one if it was chosen before", () => {
  const scopes = scopesOf(tree, devices, "sw1");
  assert.deepEqual(scopes.around.map((s) => [s.id, s.count]), [["Switchler", 1], ["Ankara", 1]]);
  assert.equal(firstScope(scopes, "sw1", null), "Switchler");
  assert.equal(firstScope(scopes, "sw1", "Ankara"), "Ankara");
});

test("without a device around nothing is chosen", () => {
  assert.equal(firstScope(scopesOf(tree, devices, "n1"), "n1", null), undefined);
  // Unless it was chosen for this folder before.
  assert.equal(firstScope(scopesOf(tree, devices, "n1"), "n1", null, "Almaty"), "Almaty");
  assert.equal(firstScope(scopesOf(tree, devices, "web1"), "web1", null, "Almaty"), "Ankara");
  assert.equal(firstScope(scopesOf(tree, devices, null), null, null), null);
  assert.equal(firstScope(scopesOf(tree, devices, null), null, "Almaty"), "Almaty");
});

test("hosts of a scope", () => {
  assert.deepEqual(scopeHosts(tree, "Almaty").map((n) => n.id), ["kz-sw"]);
  assert.equal(scopeHosts(tree, null).length, 6);
  assert.deepEqual(scopeHosts(tree, undefined), []);
  assert.equal(pathOf(tree, "sw1"), "Ankara / Switchler");
});
