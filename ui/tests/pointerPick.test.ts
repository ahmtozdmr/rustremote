import assert from "node:assert/strict";
import { test } from "node:test";
import { PointerPick } from "../src/pointerPick.ts";

const at = (screenX: number, screenY: number) => ({ screenX, screenY });

test("a list under a resting pointer chooses nothing", () => {
  const pick = new PointerPick();
  assert.equal(pick.moved(at(5, 5)), false);
  pick.enter(at(5, 5));
  assert.equal(pick.moved(at(5, 5)), false);
  assert.equal(pick.moved(at(5, 5)), false);
});

test("a real move chooses, and resting again does not", () => {
  const pick = new PointerPick();
  pick.enter(at(5, 5));
  assert.equal(pick.moved(at(5, 6)), true);
  assert.equal(pick.moved(at(5, 6)), false);
});

test("a move made while the list was closed does not count", () => {
  const pick = new PointerPick();
  pick.enter(at(5, 5));
  assert.equal(pick.moved(at(6, 5)), true);
  pick.enter(at(80, 90));
  assert.equal(pick.moved(at(80, 90)), false);
});
