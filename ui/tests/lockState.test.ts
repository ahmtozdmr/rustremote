import assert from "node:assert/strict";
import { test } from "node:test";
import { isLocked, reloads, setLocked, whenUnlocked } from "../src/lockState.ts";

test("a reconnect waits for the vault, once", () => {
  const done: string[] = [];
  whenUnlocked(() => done.push("open"));
  assert.deepEqual(done, ["open"]);
  setLocked(true);
  assert.ok(isLocked());
  whenUnlocked(() => done.push("kept"));
  const cancel = whenUnlocked(() => done.push("tab was closed"));
  cancel();
  assert.deepEqual(done, ["open"]);
  setLocked(false);
  setLocked(true);
  setLocked(false);
  assert.deepEqual(done, ["open", "kept"]);
});

test("keys that load the page again", () => {
  const key = (key: string, ctrlKey = false) => ({ key, ctrlKey, metaKey: false });
  assert.ok(reloads(key("F5")) && reloads(key("F5", true)) && reloads(key("R", true)));
  assert.ok(!reloads(key("r")) && !reloads(key("c", true)));
});
