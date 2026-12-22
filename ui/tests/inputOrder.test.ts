import assert from "node:assert/strict";
import { test } from "node:test";
import { inOrder } from "../src/inputOrder.ts";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test("input arrives in the order it was typed, per session", async () => {
  const got: string[] = [];
  const write = inOrder<string>(async (session, data) => {
    // The first one is the slowest.
    await wait(data === "a" ? 20 : 1);
    got.push(session + data);
  });
  await Promise.all([write("1", "a"), write("1", "b"), write("2", "x"), write("1", "c")]);
  assert.deepEqual(got, ["2x", "1a", "1b", "1c"]);
});

test("a failed write reports its error and the next one still runs", async () => {
  const got: string[] = [];
  const write = inOrder<string>(async (_, data) => {
    if (data === "bad") throw new Error("closed");
    got.push(data);
  });
  const bad = write("1", "bad");
  const good = write("1", "good");
  await assert.rejects(bad, /closed/);
  await good;
  assert.deepEqual(got, ["good"]);
});
