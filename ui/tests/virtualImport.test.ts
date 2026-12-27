import assert from "node:assert/strict";
import { test } from "node:test";
import type { VirtualInventory, VirtualRow } from "../src/api.ts";
import { isKnownPage } from "../src/management.ts";
import { changeCount, CHOICES, firstPicks, keptPicks, sourceAt, startAddress, protocolOf, rowsOf, selectionOf, SOURCES, sourceOfPage, tabCount, toggled } from "../src/virtualImport.ts";

const row = (key: string, more: Partial<VirtualRow> = {}): VirtualRow => ({
  key, kind: "vm", name: key, node: "pve1", vmid: 1, running: true, windows: false, addresses: ["10.0.0.1", "10.0.0.2"],
  noAddress: null, tags: [], status: "new", cluster: null, id: null, path: null, rename: null, readdress: null, ...more,
});
const inventory: VirtualInventory = {
  id: "i", name: "ankara", templates: 0, folder: null, clusters: [], gone: [{ id: "x", path: "a / b" }],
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
  assert.deepEqual(selection, { add: [{ key: "a", host: "10.0.0.1", protocol: null, name: null }], rename: ["c"], readdress: ["c"] });
  assert.equal(changeCount(selection), 2);
});

test("a row without an address is added once one is typed", () => {
  const picks = { ...firstPicks(inventory), add: toggled(new Set(["a"]), ["b"], true) };
  assert.equal(selectionOf(inventory, picks).add.length, 1);
  const typed = selectionOf(inventory, { ...picks, hosts: { b: " 10.0.0.9 ", a: "10.0.0.2" }, protocols: { a: "rdp" }, names: { a: " shop ", b: " " } });
  assert.deepEqual(typed.add, [{ key: "a", host: "10.0.0.2", protocol: "rdp", name: "shop" }, { key: "b", host: "10.0.0.9", protocol: null, name: null }]);
});

test("every row is in one list, and the filter looks at name, address and tag", () => {
  for (const tab of ["new", "no_address", "changed", "exists", "deleted", "same", "gone"] as const) assert.equal(tabCount(inventory, tab), 1, tab);
  assert.equal(rowsOf(inventory, "new", "PROD 10.0.0.2").length, 1);
  assert.equal(rowsOf(inventory, "new", "test").length, 0);
});

test("reading a cluster again keeps what the user has picked", () => {
  const picks = { ...firstPicks(inventory), add: new Set(["d", "b"]), hosts: { b: "10.0.0.9", a: "10.0.0.2" } };
  const found = (key: string) => ({ ...inventory, rows: inventory.rows.map((x) => (x.key === key ? row(key) : x)) });
  // Another row has got its address; "a" was taken out by hand and stays out.
  const next = keptPicks({ ...inventory, rows: [...inventory.rows, row("z", { addresses: [] })] }, { ...inventory, rows: [...inventory.rows, row("z")] }, picks);
  assert.deepEqual([...next.add].sort(), ["b", "d", "z"]);
  assert.deepEqual(next.hosts, { b: "10.0.0.9", a: "10.0.0.2" });
  // The typed address gives way to the real one.
  assert.deepEqual(keptPicks(inventory, found("b"), picks).hosts, { a: "10.0.0.2" });
});

test("the management page of a host tells the system", () => {
  assert.equal(sourceOfPage("prism"), "nutanix");
  assert.equal(sourceOfPage("vmware"), "vmware");
  assert.equal(sourceOfPage("fortigate"), null);
  for (const source of SOURCES) assert.ok(isKnownPage(source.page));
});

test("the port tells a Datacenter Manager from Proxmox VE", () => {
  assert.deepEqual(CHOICES.map((x) => x.id), ["proxmox", "vmware", "nutanix"]);
  for (const text of ["192.0.2.1:8443", " https://pdm.example.com:8443/#view ", "[2001:db8::1]:8443"]) assert.equal(sourceAt("proxmox", text), "proxmox_datacenter", text);
  for (const text of ["", "192.0.2.1", "192.0.2.1:8006", "2001:db8::8443", "192.0.2.1:84430", "https://pve.example.com/x:8443"]) assert.equal(sourceAt("proxmox_datacenter", text), "proxmox", text);
  assert.equal(sourceAt("vmware", "192.0.2.1:8443"), "vmware");
  assert.equal(startAddress("proxmox_datacenter", "192.0.2.1"), "192.0.2.1:8443");
  assert.equal(startAddress("proxmox_datacenter", "https://pdm.example.com/"), "pdm.example.com:8443");
  assert.equal(startAddress("proxmox_datacenter", "https://pdm.example.com:8443"), "https://pdm.example.com:8443");
  assert.equal(startAddress("proxmox_datacenter", "2001:db8::1"), "[2001:db8::1]:8443");
  assert.equal(startAddress("proxmox", "192.0.2.1"), "192.0.2.1");
});

test("Windows machines get RDP unless changed", () => {
  const picks = firstPicks(inventory);
  assert.equal(protocolOf(row("w", { windows: true }), picks), "rdp");
  assert.equal(protocolOf(row("w", { windows: true }), { ...picks, protocols: { w: "ssh" } }), "ssh");
  assert.equal(protocolOf(row("a"), picks), "ssh");
});
