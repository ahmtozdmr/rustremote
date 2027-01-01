import assert from "node:assert/strict";
import { test } from "node:test";
import { clipboardKey } from "../src/terminalKeys.ts";

const press = (key: string, mods: { shift?: boolean; alt?: boolean; ctrl?: boolean; meta?: boolean } = {}) => ({
  key,
  ctrlKey: mods.ctrl ?? true,
  shiftKey: !!mods.shift,
  altKey: !!mods.alt,
  metaKey: !!mods.meta,
});

test("Ctrl+C copies a selection and is the interrupt without one", () => {
  assert.equal(clipboardKey(press("c"), true, false), "copy");
  assert.equal(clipboardKey(press("c"), false, false), null);
  assert.equal(clipboardKey(press("C"), false, false), null, "Caps Lock");
});

test("Ctrl+Shift+C never interrupts", () => {
  assert.equal(clipboardKey(press("C", { shift: true }), true, false), "copy");
  assert.equal(clipboardKey(press("C", { shift: true }), false, false), "ignore");
});

test("Ctrl+V and Ctrl+Shift+V paste", () => {
  assert.equal(clipboardKey(press("v"), false, false), "paste");
  assert.equal(clipboardKey(press("V", { shift: true }), true, false), "paste");
});

test("other keys stay with the terminal", () => {
  for (const e of [press("c", { ctrl: false }), press("v", { ctrl: false }), press("d"), press("q"), press("c", { alt: true }), press("v", { alt: true }), press("v", { meta: true })])
    assert.equal(clipboardKey(e, true, false), null);
});
