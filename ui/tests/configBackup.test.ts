import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { ConfigVersion, DeviceReport, Tree, TreeNode } from "../src/api.ts";
import { baseOf, CONFIG_COMMANDS, configFileName, groupOfReport, guessKinds, histories } from "../src/configBackup.ts";

const node = (id: string, over: Partial<TreeNode> = {}): TreeNode =>
  ({ id, name: id, parent: null, isFolder: false, children: [], host: "10.0.0.1", port: 22, protocol: "ssh", tags: [], ownTags: [], ...over }) as TreeNode;
const version = (id: string, nodeId: string, takenAt: number, over: Partial<ConfigVersion> = {}): ConfigVersion => ({
  id, nodeId, takenAt, checkedAt: takenAt, stored: 1, kind: "cisco", name: nodeId, host: "10.0.0.1", complete: true, note: null, lines: 1, bytes: 1, added: null, removed: null, ...over,
});

test("the commands shown are the ones Rust sends", () => {
  const rust = readFileSync(new URL("../../crates/core/src/device_config.rs", import.meta.url), "utf8");
  for (const [kind, command] of Object.entries(CONFIG_COMMANDS)) assert.match(rust.toLowerCase(), new RegExp(`self::${kind} => "${command.replace(/[|]/g, "\\|")}"`), kind);
});

test("the kind comes from the host first, then from the nearest folder", () => {
  const folders = [node("network", { name: "Cisco ve diğerleri", isFolder: true }), node("edge", { name: "FortiGate", isFolder: true, parent: "network" })];
  const hosts = [node("core-01", { parent: "network" }), node("fw", { parent: "edge" }), node("huawei-sw", { parent: "edge" }), node("x", { ownTags: ["Juniper"] }), node("web01")];
  const kinds = guessKinds({ roots: [], nodes: [...folders, ...hosts] } as Tree, hosts);
  assert.deepEqual(Object.fromEntries(kinds), { "core-01": "cisco", fw: "fortigate", "huawei-sw": "huawei", x: "juniper" });
});

test("the device that changed last comes first, one that is gone stays", () => {
  const list = [version("b2", "b", 300, { added: 1, removed: 0 }), version("a1", "a", 200, { checkedAt: 900 }), version("c1", "gone", 150), version("b1", "b", 100)];
  const found = histories(list, new Map([["a", node("a", { name: "sw-a" })], ["b", node("b")]]));
  assert.deepEqual(found.map((d) => [d.name, d.changedAt, d.checkedAt, d.inTree, d.versions.length]), [["b", 300, 300, true, 2], ["gone", null, 150, false, 1], ["sw-a", null, 900, true, 1]]);
});

test("a whole version is not compared with half of one", () => {
  const list = [version("4", "a", 4), version("3", "a", 3, { complete: false }), version("2", "a", 2), version("1", "a", 1, { complete: false })];
  assert.equal(baseOf(list, "4")?.id, "2");
  assert.equal(baseOf(list, "3")?.id, "2");
  assert.equal(baseOf(list, "2")?.id, "1");
  assert.equal(baseOf(list, "1"), null);
  assert.equal(baseOf(list, "x"), null);
});

test("what is no configuration counts as failed", () => {
  const of = (state: DeviceReport["state"]) => groupOfReport({ state } as DeviceReport);
  assert.deepEqual([of("changed"), of("same"), of("first"), of("not_config"), of("error"), of("skipped")], ["changed", "same", "first", "failed", "failed", "failed"]);
});

test("a file name works on Windows", () => {
  assert.match(configFileName('kat 1/2: "ana" ', 1_700_000_000), /^kat 1_2_ _ana_-\d{4}-\d\d-\d\d-\d{4}\.txt$/);
  assert.match(configFileName("...", 0), /^device-/);
});
