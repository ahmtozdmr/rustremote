import assert from "node:assert/strict";
import { test } from "node:test";
import { addToTrace, TRACE_LENGTH, tracePath, type Traces } from "../src/latencyTrace.ts";

test("only the last results are kept, for each address on its own", () => {
  const traces: Traces = new Map();
  for (let i = 0; i < TRACE_LENGTH + 5; i++) addToTrace(traces, "a", i);
  addToTrace(traces, "b", null);
  assert.equal(traces.get("a")!.length, TRACE_LENGTH);
  assert.equal(traces.get("a")!.at(-1), TRACE_LENGTH + 4);
  assert.deepEqual(traces.get("b"), [null]);
});

test("the address not used for longest is dropped first", () => {
  const traces: Traces = new Map();
  for (let i = 0; i < 100; i++) addToTrace(traces, `h${i}`, 1);
  addToTrace(traces, "h0", 1);
  addToTrace(traces, "new", 1);
  assert.equal(traces.size, 100);
  assert.ok(traces.has("h0") && traces.has("new") && !traces.has("h1"));
});

test("the newest result is at the right edge and a missing answer leaves a gap", () => {
  assert.equal(tracePath([], 34, 10), "");
  assert.equal(tracePath([20, 0], 34, 10), "M32.0 0.0L34.0 10.0");
  assert.equal(tracePath([20, null, 20], 34, 10), "M30.0 0.0M34.0 0.0");
});

test("small differences stay small, a peak fills the height", () => {
  assert.equal(tracePath([1, 2], 34, 10), "M32.0 9.5L34.0 9.0");
  assert.equal(tracePath([200], 34, 10), "M34.0 0.0");
});
