import assert from "node:assert/strict";
import { test } from "node:test";
import { asksAtStart, helloReason } from "../src/hello.ts";

const st = (hello: string, helloLevel: string | null = "start") => ({ initialized: true, unlocked: false, recovery: false, passwordless: false, hello, helloLevel }) as Parameters<typeof asksAtStart>[0];

test("Windows Hello asks by itself only at the start and only when set so", () => {
  assert.equal(asksAtStart(st("ready"), true), true);
  // Locked again: a window nobody asked for would be suspicious.
  assert.equal(asksAtStart(st("ready"), false), false);
  assert.equal(asksAtStart(st("ready", "lock"), true), false);
  for (const state of ["off", "restarted", "password_due", "failed", "broken"]) assert.equal(asksAtStart(st(state), true), false, state);
  assert.equal(asksAtStart({ ...st("ready"), unlocked: true }, true), false);
});

test("the lock screen says why the password is wanted although Hello is on", () => {
  assert.equal(helloReason("ready"), null);
  assert.equal(helloReason("off"), null);
  assert.equal(helloReason("restarted"), "hello.reason.restarted");
  assert.equal(helloReason("password_due"), "hello.reason.password_due");
  assert.equal(helloReason("failed"), "hello.reason.failed");
  assert.equal(helloReason("broken"), "hello.reason.broken");
});
