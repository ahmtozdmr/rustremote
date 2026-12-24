import assert from "node:assert/strict";
import { test } from "node:test";
import type { StoredRule, Tree, TreeNode } from "../src/api.ts";
import { captureFileName, captureFilter, firewallsOf, outcomeOfQuery, wantsSsh, type FilterForm } from "../src/firewall.ts";

const node = (id: string, over: Partial<TreeNode> = {}): TreeNode =>
  ({ id, name: id, parent: null, isFolder: false, children: [], host: "10.0.0.1", port: 22, protocol: "ssh", tags: [], ownTags: [], ...over }) as TreeNode;
const form = (over: Partial<FilterForm> = {}): FilterForm => ({ a: "", b: "", port: "", protocol: "any", own: null, withoutSsh: true, ...over });

test("firewalls come first, switches and servers stay available", () => {
  const nodes = [node("web01"), node("fortigate-2"), node("huawei-sw"), node("paloalto-dc"), node("fortigate-10"), node("fw-rdp", { protocol: "rdp" })];
  const { known, others } = firewallsOf({ roots: [], nodes } as Tree);
  assert.deepEqual(known.map((k) => [k.node.id, k.kind]), [["fortigate-2", "fortigate"], ["fortigate-10", "fortigate"], ["paloalto-dc", "paloalto"]]);
  assert.deepEqual(others.map((n) => n.id), ["huawei-sw", "web01"]);
});

test("the filter leaves the own connection out", () => {
  assert.equal(captureFilter(form(), 22), "not port 22");
  assert.equal(captureFilter(form({ withoutSsh: false }), 22), "");
  assert.equal(captureFilter(form({ a: " 10.1.1.5 ", b: "10.1.1.9", protocol: "tcp", port: "443" }), 2222), "host 10.1.1.5 and host 10.1.1.9 and tcp and port 443 and not port 2222");
  assert.equal(captureFilter(form({ protocol: "icmp", port: "443", withoutSsh: false }), 22), "icmp");
  // Without brackets, "or" would let the connection back in.
  assert.equal(captureFilter(form({ own: "host 10.1.1.5 or icmp" }), 22), "(host 10.1.1.5 or icmp) and not port 22");
  assert.equal(captureFilter(form({ own: "port 53" }), 22), "port 53 and not port 22");
  assert.ok(wantsSsh(form({ port: "22" }), 22) && !wantsSsh(form({ port: "443" }), 22));
});

test("the backup says what a FortiGate leaves open", () => {
  const answer = { verdict: "matched", rule: "7", action: null } as const;
  const stored = (over: Partial<StoredRule>): StoredRule => ({ name: null, action: "accept", disabled: false, lines: [], checkedAt: 1, ...over });
  const of = (rule: StoredRule | null, state = "done") => outcomeOfQuery({ state, answer, stored: rule });
  assert.equal(of(null), "matched");
  assert.equal(of(stored({})), "allow");
  assert.equal(of(stored({ action: "deny" })), "deny");
  assert.equal(of(stored({ action: "ipsec" })), "matched");
  assert.equal(of(stored({ disabled: true })), "matched");
  assert.equal(of(stored({}), "timeout"), "unfinished");
  assert.equal(outcomeOfQuery({ state: "done", answer: { verdict: "no_rule", rule: null, action: null }, stored: null }), "no_rule");
});

test("the file name fits Windows", () => {
  assert.match(captureFileName("fw/merkez", Date.UTC(2026, 11, 24, 5)), /^fw_merkez-2026-12-2\d-\d{4}\.pcapng$/);
});
