import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { AuditVerdict, ComparedDevice, DeviceCheck, InventoryDevice, ReadReport, TopicDiff } from "../src/api.ts";
import { CONFIG_KINDS } from "../src/configBackup.ts";
import { auditState, CHECK_GROUPS, compareVersions, filterInventory, groupOfCheck, groupOfRead, INVENTORY_COMMANDS, isOld, openCheck, READ_GROUPS, sortInventory, STATE_COMMANDS } from "../src/deviceRead.ts";
import en from "../src/i18n/en.ts";

/** The commands of one function of a Rust file, by kind. */
function rustCommands(file: string, name: string): Record<string, string[]> {
  const code = readFileSync(new URL(`../../crates/core/src/${file}`, import.meta.url), "utf8");
  const body = code.slice(code.indexOf(`pub fn ${name}`)).split("\n}\n")[0]!;
  const parts = body.split(/ConfigKind::(\w+) =>/).slice(1);
  const found: Record<string, string[]> = {};
  for (let i = 0; i < parts.length; i += 2) found[parts[i]!.toLowerCase()] = [...parts[i + 1]!.matchAll(/"([^"]+)"/g)].map((m) => m[1]!);
  return found;
}

test("the commands shown are the ones Rust sends", () => {
  assert.deepEqual(rustCommands("device_state.rs", "state_commands"), STATE_COMMANDS);
  assert.deepEqual(rustCommands("device_inventory.rs", "inventory_commands"), INVENTORY_COMMANDS);
  assert.deepEqual(Object.keys(STATE_COMMANDS), CONFIG_KINDS);
});

test("every text that is put together from a word exists", () => {
  const code = readFileSync(new URL("../../crates/core/src/config_search.rs", import.meta.url), "utf8");
  const rules = [...code.matchAll(/^ {8}rule\(\s*"(\w+)"/gm)].map((m) => m[1]);
  assert.ok(rules.length >= 5);
  const topics = ["interfaces", "neighbours", "bgp", "ospf", "routes", "macs"];
  const keys = [
    ...rules.map((r) => `audit.rule_${r}`),
    ...topics.map((topic) => `check.topic_${topic}`),
    ...CHECK_GROUPS.map((g) => `check.group_${g}`),
    ...READ_GROUPS.map((g) => `read.group_${g}`),
    ...["bad", "unsure", "ok"].map((s) => `audit.state_${s}`),
    ...["found", "wide", "none"].map((g) => `lookup.group_${g}`),
    ...["before", "after", "inventory"].map((p) => `read.show_${p}`),
    ...["read", "partly", "not_understood"].map((s) => `read.state_${s}`),
    ...["timeout", "stopped", "question", "closed", "no_prompt", "skipped", "error"].map((s) => `run.state_${s}`),
    ...["name", "host", "kind", "hostname", "unit", "model", "serial", "version", "patch", "uptime", "uptime_days", "takenAt"].map((c) => `inv.col_${c}`),
    ...["stored", "search", "audit"].map((tab) => `config.tab_${tab}`),
  ];
  for (const key of keys) assert.ok(key in en, key);
});

const topic = (over: Partial<TopicDiff> = {}): TopicDiff => ({ topic: "bgp", command: "x", compared: "read", rows: [1, 1], changes: [], gone: [], new: [], ...over });
const device = (...topics: TopicDiff[]): ComparedDevice => ({ nodeId: "a", name: "a", host: "", kind: "cisco", before: 1, after: 2, topics });

test("a device is only the same when every command was answered twice", () => {
  const change = { key: "Gi1", before: "up", after: "down", worse: false };
  assert.equal(groupOfCheck(device(topic())), "same");
  assert.equal(groupOfCheck(device(topic(), topic({ compared: "missing" }))), "incomplete");
  assert.equal(groupOfCheck(device(topic({ compared: "missing" }), topic({ changes: [change] }))), "changed");
  assert.equal(groupOfCheck(device(topic({ new: ["?"] }))), "changed");
  assert.equal(groupOfCheck(device(topic({ new: ["?"] }), topic({ changes: [change, { ...change, worse: true }] }))), "worse");
});

test("an answer that nobody understood is not a good one", () => {
  const report = (over: Partial<ReadReport>): ReadReport => ({ state: "read", ended: null, answered: 6, understood: 6, asked: 6, answer: null, error: null, ms: 1, ...over });
  assert.equal(groupOfRead(report({})), "read");
  assert.equal(groupOfRead(report({ understood: 0 })), "partly");
  assert.equal(groupOfRead(report({ state: "partly", ended: "timeout" })), "partly");
  assert.equal(groupOfRead(report({ state: "not_understood" })), "failed");
  assert.equal(groupOfRead(report({ state: "error" })), "failed");
});

test("half a configuration is never called good or bad without proof", () => {
  const verdict = (ok: boolean, unsure: boolean): AuditVerdict => ({ ok, unsure, findings: [] });
  assert.deepEqual([verdict(true, false), verdict(false, true), verdict(false, false)].map(auditState), ["ok", "unsure", "bad"]);
});

test("the check that still waits for its second half is found again", () => {
  const read = (nodeId: string, phase: "before" | "after") => ({ nodeId, phase, takenAt: 1, kind: "cisco" as const, name: "", host: "" });
  const check = (id: string, ...devices: DeviceCheck["devices"]): DeviceCheck => ({ id, name: id, createdAt: 1, devices });
  const checks = [check("other", read("x", "before")), check("done", read("a", "before"), read("a", "after")), check("open", read("a", "before")), check("older", read("a", "before"))];
  assert.equal(openCheck(checks, new Set(["a"]))?.id, "open");
  assert.equal(openCheck(checks, new Set(["b"])), null);
});

test("versions are compared by their numbers", () => {
  const sorted = [
    ["7.2.5", "7.2.10", "7.4.0"],
    ["V200R011C10SPC600", "V200R019C00SPC500", "V200R019C10SPC500"],
    ["18.1R3-S6.1", "20.4R3.8", "20.4R10.1", "21.4R1"],
    ["10.1.6", "10.1.6-h3", "10.1.14"],
    ["15.2(7)E4", "15.2(7)E10", "17.09.04a"],
  ];
  for (const list of sorted) {
    assert.deepEqual([...list].reverse().sort(compareVersions), list);
    assert.ok(compareVersions(list[0]!, list[1]!) < 0 && compareVersions(list[1]!, list[0]!) > 0);
  }
  assert.equal(compareVersions("v7.2.5", "V7.2.05"), 0);
});

const stock = (name: string, over: Partial<InventoryDevice> = {}): InventoryDevice => ({
  nodeId: name, phase: "before", takenAt: 1, kind: "fortigate", name, host: "10.0.0.1", hostname: null, version: null, patch: null, uptime: null, units: [], ...over,
});

test("old versions are found within one maker, unread ones stay in sight", () => {
  const list = [
    stock("fw1", { version: "7.2.5" }),
    stock("fw2", { version: "7.2.10", units: [{ name: null, model: "FortiGate-100F", serial: "FG100F1" }] }),
    stock("fw3"),
    stock("sw1", { kind: "cisco", version: "15.2(7)E4" }),
  ];
  const names = (over: object) => filterInventory(list, { text: "", kind: "", before: "", ...over }).map((d) => d.name);
  assert.deepEqual(names({ kind: "fortigate", before: "7.2.8" }), ["fw1", "fw3"]);
  assert.deepEqual(names({ before: "7.2.8" }), ["fw1", "fw2", "fw3", "sw1"], "not across makers");
  assert.deepEqual(names({ text: "fg100f1" }), ["fw2"]);
  assert.deepEqual(sortInventory(list, "version", false).slice(0, 3).map((d) => d.name), ["fw1", "fw2", "sw1"]);
  assert.equal(sortInventory(list, "version", true).at(-1)!.name, "fw3", "unread last either way");
});

test("an old backup is marked", () => {
  const now = 1_800_000_000;
  assert.equal(isOld(now - 29 * 86_400, now), false);
  assert.equal(isOld(now - 31 * 86_400, now), true);
});
