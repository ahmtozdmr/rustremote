import assert from "node:assert/strict";
import { test } from "node:test";
import type { VirtualInventory, VirtualRow } from "../src/api.ts";
import { isKnownPage } from "../src/management.ts";
import { changeCount, firstPicks, protocolOf, rowsOf, selectionOf, SOURCES, sourceOfPage, tabCount, toggled } from "../src/virtualImport.ts";

const row = (key: string, more: Partial<VirtualRow> = {}): VirtualRow => ({
  key, kind: "vm", name: key, node: "pve1", vmid: 1, running: true, windows: false, addresses: ["10.0.0.1", "10.0.0.2"],
  noAddress: null, tags: [], status: "new", id: null, path: null, rename: null, readdress: null, ...more,
});
const inventory: VirtualInventory = {
  id: "i", name: "ankara", templates: 0, folder: null, gone: [{ id: "x", path: "a / b" }],
  rows: [
    row("a", { tags: ["prod"] }),
    row("b", { addresses: [], noAddress: "no_agent" }),
    row("c", { status: "changed", rename: { from: "o", to: "n" }, readdress: { from: "1", to: "2" } }),
    row("d", { status: "exists" }),
    row("e", { status: "deleted" }),
    row("f", { status: "same" }),
  ],
};

test("only new ones with an address and changes are picked first", () => {
  const picks = firstPicks(inventory);
  const selection = selectionOf(inventory, picks);
  assert.deepEqual(selection, { add: [{ key: "a", host: "10.0.0.1", protocol: null }], rename: ["c"], readdress: ["c"] });
  assert.equal(changeCount(selection), 2);
});

test("a row without an address is added once one is typed", () => {
  const picks = { ...firstPicks(inventory), add: toggled(new Set(["a"]), ["b"], true) };
  assert.equal(selectionOf(inventory, picks).add.length, 1);
  const typed = selectionOf(inventory, { ...picks, hosts: { b: " 10.0.0.9 ", a: "10.0.0.2" }, protocols: { a: "rdp" } });
  assert.deepEqual(typed.add, [{ key: "a", host: "10.0.0.2", protocol: "rdp" }, { key: "b", host: "10.0.0.9", protocol: null }]);
});

test("every row is in one list, and the filter looks at name, address and tag", () => {
  for (const tab of ["new", "no_address", "changed", "exists", "deleted", "same", "gone"] as const) assert.equal(tabCount(inventory, tab), 1, tab);
  assert.equal(rowsOf(inventory, "new", "PROD 10.0.0.2").length, 1);
  assert.equal(rowsOf(inventory, "new", "test").length, 0);
});

test("the management page of a host tells the system", () => {
  assert.equal(sourceOfPage("prism"), "nutanix");
  assert.equal(sourceOfPage("vmware"), "vmware");
  assert.equal(sourceOfPage("fortigate"), null);
  for (const source of SOURCES) assert.ok(isKnownPage(source.page));
});

test("Windows machines get RDP unless changed", () => {
  const picks = firstPicks(inventory);
  assert.equal(protocolOf(row("w", { windows: true }), picks), "rdp");
  assert.equal(protocolOf(row("w", { windows: true }), { ...picks, protocols: { w: "ssh" } }), "ssh");
  assert.equal(protocolOf(row("a"), picks), "ssh");
});
