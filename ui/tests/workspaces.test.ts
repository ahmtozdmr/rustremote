import assert from "node:assert/strict";
import { test } from "node:test";
import { filterLayout, layoutOf, openTabFor, workspaceNamed } from "../src/workspaces.ts";

const tab = (key: string, id: string | null, more: { management?: boolean; status?: "connected" | "closed"; sftpOpen?: boolean } = {}) => ({
  key,
  target: id ? { kind: "node" as const, id, management: more.management } : { kind: "adhoc" as const, protocol: "ssh" as const, host: "h", port: null, username: null, password: null },
  sftpOpen: more.sftpOpen ?? false,
  status: more.status ?? ("connected" as const),
});
const split = (first: string, second: string) => ({ first, second, direction: "column" as const, ratio: 0.3 });

test("open tabs become a layout without the quick connections", () => {
  const tabs = [tab("q", null), tab("a", "1", { sftpOpen: true }), tab("b", "2"), tab("p", "1", { management: true })];
  assert.deepEqual(layoutOf(tabs, [split("b", "a")], "a"), {
    tabs: [
      { node: "1", management: false, sftp: true },
      { node: "2", management: false, sftp: false },
      { node: "1", management: true, sftp: false },
    ],
    splits: [{ first: 1, second: 0, direction: "column", ratio: 0.3 }],
    active: 0,
  });
  const mixed = layoutOf(tabs, [split("q", "a")], "q");
  assert.deepEqual([mixed.splits, mixed.active], [[], null]);
  assert.equal(layoutOf([], [], null).active, null);
});

test("a tab taken out moves the places after it", () => {
  const layout = layoutOf([tab("a", "1"), tab("b", "2"), tab("c", "3"), tab("d", "4")], [split("a", "b"), split("d", "c")], "d");
  const less = filterLayout(layout, (_, at) => at !== 0);
  assert.deepEqual(less.tabs.map((entry) => entry.node), ["2", "3", "4"]);
  assert.deepEqual(less.splits, [{ first: 2, second: 1, direction: "column", ratio: 0.3 }]);
  assert.equal(less.active, 2);
  assert.equal(filterLayout(layout, (entry) => entry.node !== "4").active, null);
});

test("each entry finds an open tab of its own", () => {
  const tabs = [tab("old", "1", { status: "closed" }), tab("live", "1"), tab("page", "1", { management: true })];
  const wanted = { node: "1", management: false, sftp: false };
  assert.equal(openTabFor(tabs, wanted, new Set())?.key, "live");
  assert.equal(openTabFor(tabs, wanted, new Set(["live"]))?.key, "old");
  assert.equal(openTabFor(tabs, wanted, new Set(["live", "old"])), null);
  assert.equal(openTabFor(tabs, { ...wanted, management: true }, new Set())?.key, "page");
  assert.equal(openTabFor([tab("q", null)], wanted, new Set()), null);
});

test("names differ by more than their case", () => {
  const list = [{ id: "1", name: "SABAH Işık", layout: { tabs: [], splits: [], active: null } }];
  assert.equal(workspaceNamed(list, " sabah ışık ")?.id, "1");
  assert.equal(workspaceNamed(list, "sabah"), null);
});

test("the log and shell of a container are not part of a layout, nor the host's tab", () => {
  const log = { ...tab("log", "1"), target: { kind: "node" as const, id: "1", docker: { ticket: null, container: "c", shell: null, sudo: false } } };
  assert.deepEqual(layoutOf([log, tab("b", "2")], [split("log", "b")], "log"), {
    tabs: [{ node: "2", management: false, sftp: false }],
    splits: [],
    active: null,
  });
  assert.equal(openTabFor([log], { node: "1", management: false, sftp: false }, new Set()), null);
});
