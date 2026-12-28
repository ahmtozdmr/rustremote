import assert from "node:assert/strict";
import { test } from "node:test";
import { openAction } from "../src/sessions.ts";

type Tab = Parameters<typeof openAction>[0][number];
const tab = (key: string, id: string, extra: Partial<Tab> = {}): Tab => ({
  key, target: { kind: "node", id }, protocol: "ssh", status: "connected", stale: false, ...extra,
});

test("an open host is focused, not opened again", () => {
  const tabs = [tab("t1", "a"), tab("t2", "b", { protocol: "rdp", status: "connecting" })];
  assert.deepEqual(openAction(tabs, { id: "a", protocol: "ssh" }), { kind: "focus", key: "t1" });
  assert.deepEqual(openAction(tabs, { id: "b", protocol: "rdp" }), { kind: "focus", key: "t2" });
  assert.deepEqual(openAction(tabs, { id: "c", protocol: "ssh" }), { kind: "new" });
});

test("a dropped or failed tab connects again in place, a live one wins", () => {
  for (const status of ["closed", "error"] as const) {
    assert.deepEqual(openAction([tab("t1", "a", { status })], { id: "a", protocol: "ssh" }), { kind: "reconnect", key: "t1" });
  }
  const two = [tab("dead", "a", { status: "error" }), tab("live", "a")];
  assert.deepEqual(openAction(two, { id: "a", protocol: "ssh" }), { kind: "focus", key: "live" });
});

test("only SSH may open a second tab", () => {
  for (const protocol of ["ssh", "sftp", "rdp", "vnc", "web"] as const) {
    const action = openAction([tab("t1", "a", { protocol })], { id: "a", protocol }, true);
    assert.equal(action.kind, protocol === "ssh" ? "new" : "focus", protocol);
  }
});

test("changed settings reopen a web tab but never cut a running session", () => {
  assert.equal(openAction([tab("t1", "a", { protocol: "web", stale: true })], { id: "a", protocol: "web" }).kind, "reconnect");
  assert.equal(openAction([tab("t1", "a", { stale: true })], { id: "a", protocol: "ssh" }).kind, "focus");
});

test("quick connect tabs do not count", () => {
  const adhoc: Tab = { ...tab("t1", ""), target: { kind: "adhoc", protocol: "ssh", host: "192.0.2.1", port: null, username: null, password: null } };
  assert.deepEqual(openAction([adhoc], { id: "a", protocol: "ssh" }), { kind: "new" });
});

test("a container's tab is not the host's tab", () => {
  const docker = { ticket: "t", container: "c", shell: null, sudo: false };
  const tabs = [tab("log", "a", { target: { kind: "node", id: "a", docker } })];
  assert.deepEqual(openAction(tabs, { id: "a", protocol: "ssh" }), { kind: "new" });
});
