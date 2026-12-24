import assert from "node:assert/strict";
import { test } from "node:test";
import { isPicked, pickAll, pickNone, togglePick, withoutClosed } from "../src/broadcast.ts";

const open = ["a", "b", "c"];

test("every tab is a target until one is taken out", () => {
  assert.equal(open.every((key) => isPicked(null, key)), true);
  const picked = togglePick(null, "b", open);
  assert.deepEqual(open.filter((key) => isPicked(picked, key)), ["a", "c"]);
  assert.deepEqual(open.filter((key) => isPicked(togglePick(picked, "b", open), key)), open);
});

test("a tab opened after a choice was made is not a target by itself", () => {
  const picked = togglePick(null, "b", open);
  assert.equal(isPicked(picked, "new"), false);
  assert.equal(isPicked(togglePick(picked, "new", [...open, "new"]), "new"), true);
});

test("all and none only change the listed tabs", () => {
  const none = pickNone(null, ["a", "b"], open);
  assert.deepEqual(open.filter((key) => isPicked(none, key)), ["c"]);
  assert.deepEqual(open.filter((key) => isPicked(pickAll(none, ["a"]), key)), ["a", "c"]);
  assert.equal(pickAll(null, ["a"]), null);
});

test("closed tabs are forgotten, and without tabs the choice starts again", () => {
  const picked = togglePick(null, "b", open);
  assert.deepEqual([...withoutClosed(picked, ["b", "c"])!], ["c"]);
  assert.equal(withoutClosed(picked, []), null);
  assert.equal(withoutClosed(picked, open), picked, "the same object when nothing changed");
});
