import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { choicesOf, listedHosts, looksLikeSubnet, sortedRows, subnetOf, suggestedName, withNews, type ScanRow } from "../src/ipScan.ts";

const row = (more: Partial<ScanRow> = {}): ScanRow => ({ address: "10.0.5.1", dns: null, open: [], ...more });
const keys = (r: ScanRow) => choicesOf(r).map((x) => x.key);

test("news fill the rows in any order, sorted by address", () => {
  let rows: ReadonlyMap<string, ScanRow> = new Map();
  rows = withNews(rows, { kind: "host", address: "10.0.5.10", open: [] });
  rows = withNews(rows, { kind: "host", address: "10.0.5.9", open: [{ port: 22, target: "ssh" }] });
  rows = withNews(rows, { kind: "name", address: "10.0.5.9", name: "srv9.example" });
  rows = withNews(rows, { kind: "host", address: "10.0.5.9", open: [{ port: 22, target: "ssh" }, { port: 445, target: null }] });
  assert.deepEqual(sortedRows(rows).map((r) => [r.address, r.dns, r.open.length]), [["10.0.5.9", "srv9.example", 2], ["10.0.5.10", null, 0]]);
});

test("the open port decides how a host is added", () => {
  assert.deepEqual(keys(row({ open: [{ port: 22, target: "ssh" }, { port: 3389, target: "rdp" }] })), ["rdp:3389", "ssh:22"]);
  assert.deepEqual(keys(row({ open: [{ port: 80, target: "http" }, { port: 443, target: "https" }, { port: 8006, target: "https" }, { port: 22, target: "ssh" }] })), ["ssh:22", "https:443", "https:8006", "http:80"]);
  // An unknown port can be anything, behind what is sure.
  assert.deepEqual(keys(row({ open: [{ port: 22, target: "ssh" }, { port: 2222, target: null }] })).slice(0, 3), ["ssh:22", "ssh:2222", "rdp:2222"]);
  assert.deepEqual(keys(row()), ["ssh:22", "rdp:3389", "vnc:5900", "https:443", "http:80"]);
  assert.equal(choicesOf(row({ open: [{ port: 8006, target: "https" }] }))[0]!.label, "Web (https) :8006");
});

test("the name comes from the name server without its domain", () => {
  assert.equal(suggestedName(row({ dns: "srv1.corp.example" })), "srv1");
  assert.equal(suggestedName(row()), "10.0.5.1");
});

test("hosts of the list are recognised by address or full name", () => {
  const node = (name: string, host: string | null, isFolder = false) => ({ id: name, name, host, isFolder }) as TreeNode;
  const listed = listedHosts([node("f", null, true), node("web", "https://10.0.5.1:8006/x"), node("ssh", "10.0.5.1"), node("dc", "DC1.corp.example")]);
  assert.equal(listed(row())?.name, "web");
  assert.equal(listed(row({ address: "10.0.5.2", dns: "dc1.corp.example" }))?.name, "dc");
  assert.equal(listed(row({ address: "10.0.5.2", dns: "dc1.other.example" })), null);
  assert.equal(listed(row({ address: "10.0.5.11" })), null);
});

test("a scan starts with the subnet of the chosen host", () => {
  assert.equal(subnetOf("192.168.1.7"), "192.168.1.x");
  assert.equal(subnetOf("https://192.168.1.7:8006/"), "192.168.1.x");
  for (const other of ["srv1", "2001:db8::1", "", null, undefined]) assert.equal(subnetOf(other), "");
});

test("a subnet typed as a host is told apart from an address and a name", () => {
  for (const text of ["10.0.5.x", "10.0.5.*", "10.0.5", " 10.0.5.0/24 ", "10.0.0.0/8", "10.0.5.1-20", "10.0.5.1 - 10.0.5.20", "10.x"]) assert.equal(looksLikeSubnet(text), true, text);
  for (const text of ["10.0.5.1", "srv-1", "x", "web1.example", "10-0-5-1.example", "10", "2001:db8::1", ""]) assert.equal(looksLikeSubnet(text), false, text);
});
