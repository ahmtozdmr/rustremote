import assert from "node:assert/strict";
import { test } from "node:test";
import { asksAtStart, asksOnReturn, AWAY_MS, helloReason, returnAfterLock } from "../src/hello.ts";

const st = (hello: string, helloLevel: string | null = "start") => ({ initialized: true, unlocked: false, recovery: false, passwordless: false, hello, helloLevel }) as Parameters<typeof asksAtStart>[0];

test("Windows Hello asks by itself only at the start and only when set so", () => {
  assert.equal(asksAtStart(st("ready"), true), true);
  // Locked again: not at once, see below.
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

test("after a lock Windows Hello asks when the person is back, not at once", () => {
  assert.equal(asksOnReturn(st("ready", "lock"), true), true);
  assert.equal(asksOnReturn(st("ready"), false), false);
  assert.equal(asksOnReturn(st("password_due"), true), false);
  assert.equal(asksOnReturn({ ...st("ready"), unlocked: true }, true), false);

  const back = returnAfterLock(0);
  assert.equal(back.moved(100, 10, 10), false);
  assert.equal(back.moved(AWAY_MS, 40, 10), false, "the hand has not left the mouse yet");
  assert.equal(back.enter(AWAY_MS + 500), false);
  assert.equal(back.moved(3 * AWAY_MS, 41, 10), false, "the pointer stands still");
  assert.equal(back.moved(3 * AWAY_MS + 1, 60, 10), true);

  const keyboard = returnAfterLock(0);
  assert.equal(keyboard.moved(AWAY_MS, 10, 10), false, "only says where the pointer is");
  assert.equal(keyboard.moved(AWAY_MS + 20, 20, 10), true);
  assert.equal(returnAfterLock(0).enter(AWAY_MS), true);
});
