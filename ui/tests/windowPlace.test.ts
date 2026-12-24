import assert from "node:assert/strict";
import { test } from "node:test";
import { keepInView } from "../src/windowPlace.ts";

/** Where the window is without being moved: 400 x 300 in a view of 1000 x 800. */
const home = { left: 300, top: 96, width: 400, height: 300 };
const view = { width: 1000, height: 800 };

test("a window goes where it is pulled", () => {
  assert.deepEqual(keepInView({ x: -120, y: 60 }, home, view), { x: -120, y: 60 });
});

test("a window stops at the edges of the screen", () => {
  assert.deepEqual(keepInView({ x: -900, y: -900 }, home, view), { x: -300, y: -96 });
  assert.deepEqual(keepInView({ x: 900, y: 900 }, home, view), { x: 300, y: 404 });
});

test("a window larger than the screen keeps its title in view", () => {
  const large = { left: -50, top: 96, width: 1100, height: 900 };
  assert.deepEqual(keepInView({ x: 0, y: 0 }, large, view), { x: 50, y: -96 });
  assert.deepEqual(keepInView({ x: 500, y: 500 }, large, view), { x: 50, y: -96 });
});
