import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { anyChecked, checkEnded, checkFailed, checkStarted, checkTarget, dueHosts, folderHealth, HIDDEN_AT_ONCE, HIDDEN_INTERVAL_MS, type CheckRecords, type HostState } from "../src/hostCheck.ts";

function host(id: string, extra: Partial<TreeNode> = {}): TreeNode {
  return {
    id, name: id, parent: null, isFolder: false, children: [], host: `${id}.example`, port: 22, protocol: "ssh", username: null,
    hasCredential: false, sftpBadge: false, expanded: false, icon: null, isFavorite: false, panel: null, ...extra,
  };
}
const folder = (id: string, parent: string | null = null) => host(id, { isFolder: true, host: null, port: null, parent });

const MINUTE = 60_000;
/** Check `nodes` at `at` and let every check end with `online`. */
function checked(nodes: TreeNode[], at: number, online: boolean, records: CheckRecords = new Map()): CheckRecords {
  for (const node of nodes) {
    checkStarted(records, node);
    checkEnded(records, node.id, online, at);
  }
  return records;
}
const due = (nodes: TreeNode[], visible: string[], records: CheckRecords, now: number) =>
  dueHosts(nodes, visible, records, MINUTE, now).map((n) => n.id);

test("unchecked hosts are due at once, visible ones first", () => {
  assert.deepEqual(due([host("a"), host("b"), folder("f"), host("empty", { host: null })], ["b"], new Map(), 0), ["b", "a"]);
});

test("an online visible host is due after the interval, a hidden one later", () => {
  const nodes = [host("seen"), host("hidden")];
  const records = checked(nodes, 0, true);
  assert.deepEqual(due(nodes, ["seen"], records, MINUTE - 1), []);
  assert.deepEqual(due(nodes, ["seen"], records, MINUTE), ["seen"]);
  assert.deepEqual(due(nodes, ["seen"], records, HIDDEN_INTERVAL_MS), ["seen", "hidden"]);
});

test("a host that stopped answering is asked again soon, then less and less often", () => {
  const nodes = [host("a")];
  const records = checked(nodes, 0, false);
  assert.deepEqual(due(nodes, ["a"], records, 14_999), []);
  assert.deepEqual(due(nodes, ["a"], records, 15_000), ["a"]);
  checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, ["a"], records, 29_999), []);
  assert.deepEqual(due(nodes, ["a"], records, 30_000), ["a"]);
  for (let i = 0; i < 50; i++) checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, ["a"], records, MINUTE - 1), []);
  assert.deepEqual(due(nodes, ["a"], records, MINUTE), ["a"]);
  // An answer starts the count again.
  checked(nodes, 0, true, records);
  checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, ["a"], records, 15_000), ["a"]);
});

test("hosts that did not answer last time wait for the others", () => {
  const nodes = [host("dead"), host("up"), host("new")];
  const records = checked([nodes[0]], 0, false);
  checked([nodes[1]], 0, true, records);
  assert.deepEqual(due(nodes, ["dead", "up", "new"], records, MINUTE), ["up", "new", "dead"]);
});

test("a running check is not started twice, a failed call frees the host", () => {
  const nodes = [host("a")];
  const records: CheckRecords = new Map();
  checkStarted(records, nodes[0]);
  assert.deepEqual(due(nodes, ["a"], records, 10 * HIDDEN_INTERVAL_MS), []);
  checkFailed(records, ["a"], 0);
  assert.deepEqual(due(nodes, ["a"], records, 14_999), []);
  assert.deepEqual(due(nodes, ["a"], records, 15_000), ["a"]);
});

test("a changed address is checked at once", () => {
  const records = checked([host("a")], 0, true);
  assert.deepEqual(due([host("a", { port: 2222 })], ["a"], records, 1), ["a"]);
  assert.notEqual(checkTarget(host("a")), checkTarget(host("a", { host: "other" })));
});

test("an answer about the old address is not taken for the new one", () => {
  const records: CheckRecords = new Map();
  checkStarted(records, host("a"));
  checkStarted(records, host("a", { port: 2222 }));
  assert.equal(checkEnded(records, "a", true, 0, checkTarget(host("a"))), false);
  assert.equal(checkEnded(records, "a", true, 0, checkTarget(host("a", { port: 2222 }))), true);
});

test("hidden hosts never take all the places", () => {
  const nodes = Array.from({ length: 100 }, (_, i) => host(`h${i}`));
  const records: CheckRecords = new Map();
  const first = dueHosts(nodes, [], records, MINUTE, 0);
  assert.equal(first.length, HIDDEN_AT_ONCE);
  for (const node of first) checkStarted(records, node);
  assert.deepEqual(due(nodes, [], records, 0), []);
  assert.deepEqual(due(nodes, ["h99"], records, 0), ["h99"]);
});

test("a folder sums up the hosts below it, subfolders included", () => {
  const nodes = [
    folder("top"), folder("sub", "top"), folder("empty"),
    host("up", { parent: "top" }), host("closed", { parent: "sub" }), host("dead", { parent: "sub" }), host("new", { parent: "sub" }),
    host("noaddress", { parent: "sub", host: null }),
  ];
  const status: Record<string, HostState> = {
    up: { state: "online", latencyMs: 3 },
    closed: { state: "port_closed", latencyMs: null },
    dead: { state: "no_reply", latencyMs: null },
  };
  const health = folderHealth(nodes, status);
  assert.deepEqual(health.get("top"), { total: 4, online: 1, service: 1, down: 1 });
  assert.deepEqual(health.get("sub"), { total: 3, online: 0, service: 1, down: 1 });
  assert.deepEqual(health.get("empty"), { total: 0, online: 0, service: 0, down: 0 });
});

test("hosts nobody has checked are not hosts that are offline", () => {
  assert.equal(anyChecked({ total: 3, online: 0, service: 0, down: 0 }), false);
  assert.equal(anyChecked({ total: 3, online: 0, service: 0, down: 1 }), true);
  assert.equal(anyChecked({ total: 3, online: 1, service: 0, down: 0 }), true);
});
