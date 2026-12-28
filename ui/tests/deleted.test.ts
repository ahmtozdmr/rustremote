import assert from "node:assert/strict";
import { test } from "node:test";
import type { DeletedNode } from "../src/api.ts";
import { daysLeft, filterDeleted, withFolders } from "../src/deleted.ts";

const DAY = 24 * 60 * 60 * 1000;
const entry = (id: string, extra: Partial<DeletedNode> = {}): DeletedNode => ({ id, name: id, isFolder: false, host: "", hosts: [], folders: [], deletedAt: 0, endsAt: 30 * DAY, hasPlace: true, folderEntry: null, ...extra });
const ids = (list: DeletedNode[]) => list.map((one) => one.id);

test("days that are left", () => {
  assert.equal(daysLeft(entry("a"), 0), 30);
  assert.equal(daysLeft(entry("a"), 1), 30);
  assert.equal(daysLeft(entry("a"), 29.5 * DAY), 1);
  assert.equal(daysLeft(entry("a"), 40 * DAY), 0);
});

test("a host in a deleted folder is found", () => {
  const list = [entry("sw-1", { host: "10.0.0.1", folders: ["Ankara", "Switch"] }), entry("İzmir", { isFolder: true, hosts: [["core", "10.9.9.9"]] })];
  assert.deepEqual(ids(filterDeleted(list, " ")), ["sw-1", "İzmir"]);
  assert.deepEqual(ids(filterDeleted(list, "10.9")), ["İzmir"]);
  assert.deepEqual(ids(filterDeleted(list, "CORE")), ["İzmir"]);
  assert.deepEqual(ids(filterDeleted(list, "ankara / sw")), ["sw-1"]);
  assert.deepEqual(ids(filterDeleted(list, "izmir")), ["İzmir"]);
  assert.deepEqual(filterDeleted(list, "yok"), []);
});

test("folders come back before what was in them", () => {
  const list = [entry("site"), entry("rack", { folderEntry: "site" }), entry("host", { folderEntry: "rack" })];
  assert.deepEqual(ids(withFolders(list, list[2]!)), ["site", "rack", "host"]);
  assert.deepEqual(ids(withFolders(list, list[0]!)), ["site"]);
  assert.deepEqual(ids(withFolders([list[2]!], list[2]!)), ["host"]);
});
