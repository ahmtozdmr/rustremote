import assert from "node:assert/strict";
import { test } from "node:test";
import type { TraceNews } from "../src/api.ts";
import { addNews, isSilent, newTrace, resultText, shownHops, timeText, traceText } from "../src/trace.ts";

const t = (key: string, vars: Record<string, string | number> = {}) => [key.replace("trace.", ""), ...Object.values(vars)].join(" ");
const play = (...news: TraceNews[]) => news.reduce(addNews, newTrace);
const start: TraceNews = { kind: "address", host: "fw", address: "192.0.2.9" };
/** The three answers of one hop. */
const hop = (n: number, from: string | null, ms: number | null = 2, last = false): TraceNews[] => [0, 1, 2].map((question) => ({ kind: "answer", hop: n, question, from, ms: from ? ms : null, last }));

test("hops are listed by distance, whatever order the answers come in", () => {
  const trace = play(start, ...hop(3, "192.0.2.9", 9, true), ...hop(1, "10.0.0.1"));
  assert.deepEqual(trace.hops.map((h) => [h.hop, h.from]), [[1, ["10.0.0.1"]], [2, []], [3, ["192.0.2.9"]]]);
  assert.equal(isSilent(trace.hops[1]), false, "still open");
  assert.equal(trace.hops[0].times.length, 3);
});

test("answers from beyond the host are dropped", () => {
  const trace = play(start, ...hop(5, "192.0.2.9", 9, true), ...hop(2, "192.0.2.9", 9, true), ...hop(1, "10.0.0.1"), { kind: "end", how: "reached" });
  assert.deepEqual([trace.last, trace.hops.length], [2, 2]);
  assert.equal(resultText(trace, t), "reached 2");
  assert.equal(shownHops(trace).silent, null);
});

test("silent hops at the end are one range, one in between keeps its line", () => {
  const silent = Array.from({ length: 27 }, (_, i) => hop(i + 4, null)).flat();
  const trace = play(start, ...hop(1, "10.0.0.1"), ...hop(2, null), ...hop(3, "10.0.0.3"), ...silent, { kind: "end", how: "lost" });
  const { shown, silent: range } = shownHops(trace);
  assert.deepEqual([shown.length, isSilent(shown[1]), range], [3, true, { from: 4, to: 30 }]);
  assert.equal(resultText(trace, t), "lost 3 10.0.0.3");
});

test("a hop with two routers shows both once", () => {
  const trace = play(start, { kind: "answer", hop: 1, question: 0, from: "10.0.0.1", ms: 1, last: false }, { kind: "answer", hop: 1, question: 1, from: "10.0.0.2", ms: 1, last: false }, { kind: "answer", hop: 1, question: 2, from: "10.0.0.1", ms: 1, last: false });
  assert.deepEqual(trace.hops[0].from, ["10.0.0.1", "10.0.0.2"]);
});

test("the result says who had no way on, and what went wrong", () => {
  const blocked: TraceNews = { kind: "end", how: "blocked" };
  assert.equal(resultText(play(start, ...hop(1, "10.0.0.1", 1, true), blocked), t), "blocked 10.0.0.1");
  assert.equal(resultText(play(start, ...hop(1, null, null, true), blocked), t), "blocked_self");
  assert.equal(resultText(play(start, ...hop(1, null), { kind: "end", how: "lost" }), t), "lost_all");
  assert.equal(resultText(play({ kind: "failed", why: "only_ipv6" }), t), "failed_only_ipv6");
  assert.equal(resultText(newTrace, t), "looking_up");
  assert.equal(resultText(play(start), t), "running");
});

test("the copied text reads like tracert", () => {
  const trace = play(start, ...hop(1, "10.0.0.1", 0.4), ...hop(2, null), ...hop(3, "192.0.2.9", 12.4, true), { kind: "name", address: "10.0.0.1", name: "gw.lan" }, { kind: "end", how: "reached" });
  assert.equal(
    traceText(trace, "fw", (address) => trace.names[address] ?? "", "24.12.2026", t),
    ["title: fw (192.0.2.9), 24.12.2026", "", "  1   <1 ms   <1 ms   <1 ms  10.0.0.1  gw.lan", "  2       *       *       *  silent", "  3   12 ms   12 ms   12 ms  192.0.2.9", "", "reached 3"].join("\n"),
  );
  assert.equal(timeText(1.4), "1 ms");
});
