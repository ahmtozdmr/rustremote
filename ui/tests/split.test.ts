import assert from "node:assert/strict";
import { test } from "node:test";
import { barBox, changeSplit, joinTabs, paneBox, partnerOf, ratioAt, splitOf, swapped, turned, withoutTabs } from "../src/split.ts";

const ab = { first: "a", second: "b", direction: "row" as const, ratio: 0.5 };
const cd = { first: "c", second: "d", direction: "column" as const, ratio: 0.3 };

test("each tab finds the other one of its split", () => {
  assert.equal(partnerOf([ab, cd], "a"), "b");
  assert.equal(partnerOf([ab, cd], "d"), "c");
  assert.equal(partnerOf([ab, cd], "x"), null);
  assert.equal(partnerOf([ab, cd], null), null);
  assert.equal(splitOf([ab, cd], "c"), cd);
});

test("a tab is in one split at most", () => {
  assert.deepEqual(joinTabs([ab, cd], "a", "c", "column"), [{ first: "a", second: "c", direction: "column", ratio: 0.5 }]);
  assert.deepEqual(joinTabs([ab], "x", "y", "row").map((s) => s.first), ["a", "x"]);
  const same = [ab];
  assert.equal(joinTabs(same, "x", "x", "row"), same);
});

test("a closed tab ends its split only", () => {
  assert.deepEqual(withoutTabs([ab, cd], ["b"]), [cd]);
  const all = [ab, cd];
  assert.equal(withoutTabs(all, ["x"]), all);
});

test("turning and swapping keep the pair and the sizes", () => {
  assert.equal(turned(ab).direction, "column");
  assert.deepEqual(turned(turned(cd)), cd);
  assert.deepEqual(swapped(cd), { first: "d", second: "c", direction: "column", ratio: 0.7 });
  assert.deepEqual(changeSplit([ab, cd], "b", turned), [turned(ab), cd]);
  const all = [ab];
  assert.equal(changeSplit(all, "x", turned), all);
});

test("no pane can be dragged away", () => {
  assert.equal(ratioAt(400, 1000), 0.4);
  assert.equal(ratioAt(-50, 1000), 0.15);
  assert.equal(ratioAt(990, 1000), 0.85);
  assert.equal(ratioAt(10, 0), 0.5);
});

/** Pixels of a CSS length from this module, in an area of `size` pixels. */
const px = (length: string | undefined, size: number): number =>
  Number(new Function(`return ${(length ?? "0px").replace("calc", "").replaceAll("100%", String(size)).replaceAll("px", "")}`)());

test("panes and bar fill the area without overlapping", () => {
  for (const right of [0, 340]) {
    for (const split of [ab, cd, { ...ab, ratio: 0.15 }]) {
      const row = split.direction === "row";
      const size = row ? 1000 : 600;
      const [near, far] = row ? (["left", "right"] as const) : (["top", "bottom"] as const);
      const one = paneBox(split, split.first, right);
      const two = paneBox(split, split.second, right);
      const bar = barBox(split, right);
      assert.equal(px(one[near], size), 0);
      const start = px(bar[near], size);
      const thick = px(row ? bar.width : bar.height, size);
      assert.ok(Math.abs(size - px(one[far], size) - start) < 0.01);
      assert.ok(Math.abs(px(two[near], size) - (start + thick)) < 0.01);
      assert.equal(px(two[far], size), row ? right : 0);
      // The side panel stays free in the other direction too.
      if (!row) assert.deepEqual([one.right, two.right, bar.right], [`${right}px`, `${right}px`, `${right}px`]);
    }
  }
});
