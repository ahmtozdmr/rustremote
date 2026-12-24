import assert from "node:assert/strict";
import { test } from "node:test";
import { GRIP, keepInView, keepReachable } from "../src/windowPlace.ts";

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

test("a window pushed over an edge leaves a part of its title to pull at", () => {
  assert.deepEqual(keepReachable({ x: -900, y: -900 }, home, view), { x: GRIP.width - 700, y: -96 });
  assert.deepEqual(keepReachable({ x: 900, y: 900 }, home, view), { x: 700 - GRIP.width, y: 704 - GRIP.height });
});

test("a window that nearly fills the screen can be moved as well", () => {
  const wide = { left: 30, top: 56, width: 940, height: 688 };
  assert.deepEqual(keepReachable({ x: 400, y: 300 }, wide, view), { x: 400, y: 300 });
});
