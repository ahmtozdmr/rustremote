import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { filterDuplicates, findDuplicates, hasLastPassword } from "../src/duplicates.ts";

const node = (id: string, extra: Partial<TreeNode>): TreeNode =>
  ({ id, parent: null, name: id, isFolder: false, children: [], host: null, port: 22, protocol: "ssh", username: null, hasCredential: false, ...extra }) as TreeNode;
const flat = (...nodes: TreeNode[]): Tree => ({ roots: nodes.map((n) => n.id), nodes });
const ids = (tree: Tree) => findDuplicates(tree).map((group) => group.hosts.map((host) => host.node.id));

test("same address, protocol and port, whatever the folder", () => {
  const tree: Tree = {
    roots: ["tr", "c"],
    nodes: [
      node("c", { host: "192.0.2.10" }),
      node("b", { host: "192.0.2.10", parent: "ank" }),
      node("a", { host: "192.0.2.10", parent: "tr" }),
      node("ank", { name: "Ankara", isFolder: true, parent: "tr", children: ["b"] }),
      node("tr", { name: "Turkey", isFolder: true, children: ["ank", "a"] }),
      node("other", { host: "192.0.2.11" }),
    ],
  };
  const groups = findDuplicates(tree);
  assert.equal(groups.length, 1);
  assert.equal(groups[0]!.address, "192.0.2.10:22");
  assert.deepEqual(groups[0]!.hosts.map((h) => [h.node.id, h.folder]), [["b", "Turkey / Ankara"], ["a", "Turkey"], ["c", ""]]);
});

test("another protocol or port is another host", () => {
  const host = "192.0.2.10";
  assert.deepEqual(ids(flat(node("a", { host }), node("b", { host, port: 2222 }), node("c", { host, protocol: "rdp", port: 3389 }), node("d", { host, protocol: "web", port: 8006 }))), []);
});

test("spelling does not matter", () => {
  assert.deepEqual(ids(flat(node("a", { host: "SRV1.example.com" }), node("b", { host: " srv1.example.com. " }))), [["a", "b"]]);
  assert.deepEqual(ids(flat(node("a", { host: "2001:db8::1" }), node("b", { host: "[2001:DB8:0:0:0:0:0:1]" }))), [["a", "b"]]);
});

test("web hosts: the port of a full address counts, and the page", () => {
  const web = (id: string, host: string, port = 443) => node(id, { host, port, protocol: "web" });
  assert.deepEqual(ids(flat(web("a", "192.0.2.5", 8006), web("b", "https://192.0.2.5:8006/"), web("c", "https://192.0.2.5"), web("d", "192.0.2.5"))), [["c", "d"], ["a", "b"]]);
  assert.deepEqual(ids(flat(web("a", "http://192.0.2.5"), web("b", "https://192.0.2.5"), web("c", "https://192.0.2.5/ui"), web("d", "https://192.0.2.5/UI"))), []);
});

test("no address and serial ports are left out", () => {
  assert.deepEqual(ids(flat(node("a", { host: "" }), node("b", { host: " " }), node("c", { host: "COM3", protocol: "serial", port: null }), node("d", { host: "COM3", protocol: "serial", port: null }), node("e", { host: "http://", protocol: "web" }), node("f", { host: "http://", protocol: "web" }))), []);
});

test("sorted by address as a number, filtered as whole groups", () => {
  const tree = flat(node("a", { host: "192.0.2.100" }), node("b", { host: "192.0.2.100", name: "İzmir" }), node("c", { host: "192.0.2.9" }), node("d", { host: "192.0.2.9" }));
  const groups = findDuplicates(tree);
  assert.deepEqual(groups.map((g) => g.address), ["192.0.2.9:22", "192.0.2.100:22"]);
  assert.deepEqual(filterDuplicates(groups, "izmir").map((g) => g.hosts.length), [2]);
  assert.equal(filterDuplicates(groups, "2.9").length, 1);
  assert.equal(filterDuplicates(groups, " ").length, 2);
});

test("the last password of its own in a group", () => {
  const tree = flat(node("a", { host: "x", ownPassword: true }), node("b", { host: "x" }));
  const [group] = findDuplicates(tree);
  assert.equal(hasLastPassword(group!, group!.hosts[0]!.node), true);
  assert.equal(hasLastPassword(group!, group!.hosts[1]!.node), false);
  group!.hosts[1]!.node.ownPassword = true;
  assert.equal(hasLastPassword(group!, group!.hosts[0]!.node), false);
});

test("5000 hosts are quick", () => {
  const nodes = Array.from({ length: 5000 }, (_, i) => node(`n${i}`, { host: `192.0.${i % 2500 >> 8}.${i % 256}` }));
  const start = performance.now();
  findDuplicates(flat(...nodes));
  assert.ok(performance.now() - start < 500);
});
