import assert from "node:assert/strict";
import { test } from "node:test";
import type { DeviceColumns, DeviceImportItem, DeviceImportPreview } from "../src/api.ts";
import { deviceName, filterDevices, mapComplete, previewCount, previewItems, protocolChoice, withProtocolChoice } from "../src/devices.ts";

const none: DeviceColumns = { ip: null, host: null, protocol: null, username: null, password: null, all: null };

test("the search needs every word", () => {
  const list = [
    { ip: "192.0.2.5", host: "pve1", protocol: "ssh" as const, username: "root" },
    { ip: "192.0.2.6", host: null, protocol: null, username: "Admin" },
  ];
  const ips = (query: string) => filterDevices(list, query).map((e) => e.ip);
  assert.deepEqual(ips(""), ["192.0.2.5", "192.0.2.6"]);
  assert.deepEqual(ips("192.0.2 ADMIN"), ["192.0.2.6"]);
  assert.deepEqual(ips("pve1 ssh"), ["192.0.2.5"]);
  assert.deepEqual(ips("pve1 admin"), []);
  assert.deepEqual(list.map(deviceName), ["192.0.2.5 (pve1)", "192.0.2.6"]);
});

test("the protocol is a column or the same for all rows", () => {
  const column = withProtocolChoice({ ...none, all: "ssh" }, "c4");
  assert.deepEqual([column.protocol, column.all, protocolChoice(column)], [4, null, "c4"]);
  const all = withProtocolChoice(column, "web");
  assert.deepEqual([all.protocol, all.all, protocolChoice(all)], [null, "web", "web"]);
  assert.equal(protocolChoice(withProtocolChoice(all, "")), "");
});

test("an address and the password have to be mapped", () => {
  assert.equal(mapComplete({ ...none, password: 0 }), false);
  assert.equal(mapComplete({ ...none, password: 0, host: 1 }), true);
  assert.equal(mapComplete({ ...none, ip: 0, username: 1 }), false);
});

test("the preview is split into lists", () => {
  const item = (line: number, part: Partial<DeviceImportItem>): DeviceImportItem => ({
    line,
    ip: "192.0.2.5",
    host: null,
    protocol: null,
    username: "root",
    status: "new",
    hosts: 1,
    repeated: false,
    number: false,
    spaces: false,
    ...part,
  });
  const preview: DeviceImportPreview = {
    items: [item(2, { repeated: true }), item(3, { status: "same", hosts: 0 }), item(4, { status: "conflict", spaces: true })],
    skipped: [{ line: 5, reason: "no_password" }],
    missing: [],
    connections: 3,
    covered: 1,
  };
  assert.deepEqual(previewItems(preview, "new").map((i) => i.line), [2]);
  assert.deepEqual(previewItems(preview, "repeated").map((i) => i.line), [2]);
  assert.deepEqual(previewItems(preview, "no_host").map((i) => i.line), [3]);
  assert.deepEqual(previewItems(preview, "check").map((i) => i.line), [4]);
  assert.deepEqual([previewCount(preview, "conflict"), previewCount(preview, "skipped"), previewCount(preview, "missing")], [1, 1, 0]);
});
