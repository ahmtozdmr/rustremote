import assert from "node:assert/strict";
import { test } from "node:test";
import { appKey, withKeys } from "../src/mac.ts";
import { clipboardKey, terminalAppKey } from "../src/terminalKeys.ts";

const press = (mods: { ctrl?: boolean; meta?: boolean; shift?: boolean }, key = "c") => ({ key, ctrlKey: !!mods.ctrl, metaKey: !!mods.meta, shiftKey: !!mods.shift, altKey: false });

test("on macOS the app listens to Command and leaves Ctrl to the shell", () => {
  assert.equal(appKey(press({ meta: true }), true), true);
  assert.equal(appKey(press({ ctrl: true }), true), false);
  assert.equal(appKey(press({ ctrl: true }), false), true);
  for (const selected of [true, false]) for (const key of ["c", "v"]) assert.equal(clipboardKey(press({ ctrl: true }, key), selected, true), null);
  assert.equal(terminalAppKey(press({ meta: true }), true), true);
  assert.equal(terminalAppKey(press({ ctrl: true }), true), false);
  assert.equal(terminalAppKey(press({ ctrl: true }), false), true);
  assert.equal(terminalAppKey(press({ meta: true }), false), false);
});

test("texts name the keys of the system", () => {
  assert.equal(withKeys("Ctrl+K: ara · Ctrl+Shift+Q: hızlı bağlan", undefined, true), "Cmd+K: ara · Cmd+Shift+O: hızlı bağlan");
  assert.equal(withKeys("Strg+Umschalt+Q, Strg + Klick", undefined, true), "Cmd+Umschalt+O, Cmd + Klick");
  assert.equal(withKeys("Ctrl+K", undefined, false), "Ctrl+K");
});

test("keys for the other computer stay as they are", () => {
  assert.equal(withKeys("Ctrl+V", "rdpcopy.ready", true), "Ctrl+V");
});
