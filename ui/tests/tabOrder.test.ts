import assert from "node:assert/strict";
import { test } from "node:test";
import { dropIndex, isDrag, moveInGroup, stableOrder } from "../src/tabOrder.ts";

const keys = (items: { key: string }[]) => items.map((i) => i.key).join(" ");
const tabs = (text: string) => text.split(" ").map((key) => ({ key }));

test("a click with a shaky hand is no drag", () => {
  assert.equal(isDrag(0, 0), false);
  assert.equal(isDrag(5, 0), false);
  assert.equal(isDrag(-4, 4), false);
  assert.equal(isDrag(6, 0), true);
  assert.equal(isDrag(-6, 0), true);
  assert.equal(isDrag(0, 6), true);
});

test("the drop position is the gap nearest to the pointer", () => {
  const boxes = [
    { left: 0, right: 100 },
    { left: 100, right: 160 },
    { left: 160, right: 300 },
  ];
  assert.equal(dropIndex(boxes, -50), 0);
  assert.equal(dropIndex(boxes, 49), 0);
  assert.equal(dropIndex(boxes, 51), 1);
  assert.equal(dropIndex(boxes, 129), 1);
  assert.equal(dropIndex(boxes, 131), 2);
  assert.equal(dropIndex(boxes, 999), 3);
  assert.equal(dropIndex([], 10), 0);
});

test("a tab moves to the left and to the right", () => {
  const all = tabs("a b c d");
  const group = ["a", "b", "c", "d"];
  assert.equal(keys(moveInGroup(all, group, "a", 3)), "b c a d");
  assert.equal(keys(moveInGroup(all, group, "a", 4)), "b c d a");
  assert.equal(keys(moveInGroup(all, group, "d", 0)), "d a b c");
  assert.equal(keys(moveInGroup(all, group, "c", 1)), "a c b d");
});

test("dropping a tab where it was changes nothing", () => {
  const all = tabs("a b c");
  assert.equal(moveInGroup(all, ["a", "b", "c"], "b", 1), all);
  assert.equal(moveInGroup(all, ["a", "b", "c"], "b", 2), all);
});

test("tabs of other groups keep their places, so the order of the groups stays", () => {
  // Groups follow their first tab: moving a1 to the end must not put group b first.
  const all = tabs("a1 b1 a2 b2 a3");
  assert.equal(keys(moveInGroup(all, ["a1", "a2", "a3"], "a1", 3)), "a2 b1 a3 b2 a1");
  assert.equal(keys(moveInGroup(all, ["b1", "b2"], "b2", 0)), "a1 b2 a2 b1 a3");
});

test("a tab that was closed or opened during the drag does no harm", () => {
  const all = tabs("a c d");
  assert.equal(moveInGroup(all, ["a", "b", "c"], "b", 0), all);
  // b was closed while a was dragged behind it.
  assert.equal(keys(moveInGroup(all, ["a", "b", "c"], "a", 2)), "a c d");
  assert.equal(keys(moveInGroup(all, ["a", "b", "c"], "a", 3)), "c a d");
});

test("the tab objects stay the same, so no session is started again", () => {
  const all = tabs("a b c");
  const moved = moveInGroup(all, ["a", "b", "c"], "c", 0);
  assert.deepEqual(new Set(moved), new Set(all));
  assert.equal(moved[0], all[2]);
});

test("the sessions are drawn in an order that does not depend on the tabs", () => {
  const all = tabs("c a b");
  assert.equal(keys(stableOrder(all)), "a b c");
  assert.equal(keys(stableOrder(moveInGroup(all, ["c", "a", "b"], "c", 3))), "a b c");
  // A new tab goes in between without moving the others.
  assert.equal(keys(stableOrder([...all, { key: "aa" }])), "a aa b c");
  assert.equal(keys(all), "c a b");
});
