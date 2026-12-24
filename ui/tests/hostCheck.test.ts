import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { allChecked, anyChecked, checkEnded, checkFailed, checkStarted, checkTarget, dueHosts, folderHealth, forgetOld, hostSum, STALE_MS, type CheckRecords, type HostState } from "../src/hostCheck.ts";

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
const due = (nodes: TreeNode[], records: CheckRecords, now: number) => dueHosts(nodes, records, MINUTE, now).map((n) => n.id);

test("unchecked hosts are due at once, folders and hosts without an address never", () => {
  assert.deepEqual(due([host("a"), host("b"), folder("f"), host("empty", { host: null })], new Map(), 0), ["a", "b"]);
});

test("an online host is due after the interval", () => {
  const nodes = [host("a")];
  const records = checked(nodes, 0, true);
  assert.deepEqual(due(nodes, records, MINUTE - 1), []);
  assert.deepEqual(due(nodes, records, MINUTE), ["a"]);
});

test("a host that stopped answering is asked again soon, then less and less often", () => {
  const nodes = [host("a")];
  const records = checked(nodes, 0, false);
  assert.deepEqual(due(nodes, records, 14_999), []);
  assert.deepEqual(due(nodes, records, 15_000), ["a"]);
  checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, records, 29_999), []);
  assert.deepEqual(due(nodes, records, 30_000), ["a"]);
  for (let i = 0; i < 50; i++) checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, records, MINUTE - 1), []);
  assert.deepEqual(due(nodes, records, MINUTE), ["a"]);
  // An answer starts the count again.
  checked(nodes, 0, true, records);
  checked(nodes, 0, false, records);
  assert.deepEqual(due(nodes, records, 15_000), ["a"]);
});

test("hosts that did not answer last time wait for the others", () => {
  const nodes = [host("dead"), host("up"), host("new")];
  const records = checked([nodes[0]], 0, false);
  checked([nodes[1]], 0, true, records);
  assert.deepEqual(due(nodes, records, MINUTE), ["up", "new", "dead"]);
});

test("a running check is not started twice, a failed call frees the host", () => {
  const nodes = [host("a")];
  const records: CheckRecords = new Map();
  checkStarted(records, nodes[0]);
  assert.deepEqual(due(nodes, records, 100 * MINUTE), []);
  checkFailed(records, ["a"], 0);
  assert.deepEqual(due(nodes, records, 14_999), []);
  assert.deepEqual(due(nodes, records, 15_000), ["a"]);
});

test("a changed address is checked at once", () => {
  const records = checked([host("a")], 0, true);
  assert.deepEqual(due([host("a", { port: 2222 })], records, 1), ["a"]);
  assert.notEqual(checkTarget(host("a")), checkTarget(host("a", { host: "other" })));
});

test("an answer about the old address is not taken for the new one", () => {
  const records: CheckRecords = new Map();
  checkStarted(records, host("a"));
  checkStarted(records, host("a", { port: 2222 }));
  assert.equal(checkEnded(records, "a", true, 0, checkTarget(host("a"))), false);
  assert.equal(checkEnded(records, "a", true, 0, checkTarget(host("a", { port: 2222 }))), true);
});

test("a second message about the same check is not a second failure", () => {
  const nodes = [host("a")];
  const records = checked(nodes, 0, false);
  assert.equal(checkEnded(records, "a", false, 0), true);
  assert.deepEqual(due(nodes, records, 15_000), ["a"]);
});

test("old results are forgotten, running checks are not", () => {
  const records = checked([host("old"), host("again")], 0, true);
  checked([host("new")], STALE_MS, true, records);
  checkStarted(records, host("again"));
  assert.deepEqual(forgetOld(records, STALE_MS + 1), ["old"]);
  assert.deepEqual([...records.keys()], ["again", "new"]);
});

test("a folder sums up the hosts below it, subfolders included", () => {
  const nodes = [
    folder("top"), folder("sub", "top"), folder("empty"),
    host("up", { parent: "top" }), host("closed", { parent: "sub" }), host("dead", { parent: "sub" }), host("new", { parent: "sub" }), host("vpn", { parent: "sub" }),
    host("noaddress", { parent: "sub", host: null }),
  ];
  const status: Record<string, HostState> = {
    up: { state: "online", latencyMs: 3 },
    closed: { state: "port_closed", latencyMs: null },
    dead: { state: "no_reply", latencyMs: null },
    vpn: { state: "network_silent", latencyMs: null },
  };
  const health = folderHealth(nodes, status);
  assert.deepEqual(health.get("top"), { total: 5, online: 1, service: 1, down: 1, silent: 1 });
  assert.deepEqual(health.get("sub"), { total: 4, online: 0, service: 1, down: 1, silent: 1 });
  assert.deepEqual(health.get("empty"), { total: 0, online: 0, service: 0, down: 0, silent: 0 });
});

test("a sum is only complete when every host was asked", () => {
  const nodes = [host("a"), host("b")];
  const online: HostState = { state: "online", latencyMs: 1 };
  const sum = (status: Record<string, HostState>) => hostSum(nodes, status);
  assert.deepEqual([anyChecked(sum({})), allChecked(sum({}))], [false, false]);
  assert.deepEqual([anyChecked(sum({ a: online })), allChecked(sum({ a: online }))], [true, false]);
  assert.deepEqual([anyChecked(sum({ a: online, b: online })), allChecked(sum({ a: online, b: online }))], [true, true]);
  assert.equal(allChecked(sum({ a: online, b: { state: "network_silent", latencyMs: null } })), false);
  assert.equal(allChecked(hostSum([], {})), false);
});
