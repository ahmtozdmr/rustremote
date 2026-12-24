import assert from "node:assert/strict";
import { test } from "node:test";
import { LOOKS, resolveLook } from "../src/looks.ts";

test("an update keeps the classic look, a new installation starts with neon", () => {
  assert.equal(resolveLook(null, true).id, "classic");
  assert.equal(resolveLook(null, false).id, "neon");
});

test("a stored look is used, an unknown one gives the classic look", () => {
  for (const look of LOOKS) {
    assert.equal(resolveLook(look.id, true), look);
    assert.equal(resolveLook(look.id, false), look);
  }
  assert.equal(resolveLook("of_a_newer_version", false).id, "classic");
});

test("the classic look has no switch on, and no two looks are the same", () => {
  const { fresh, glow, cabin } = resolveLook("classic", false);
  assert.deepEqual([fresh, glow, cabin], [false, false, false]);
  assert.equal(new Set(LOOKS.map((l) => `${l.fresh}${l.glow}${l.cabin}`)).size, LOOKS.length);
});
