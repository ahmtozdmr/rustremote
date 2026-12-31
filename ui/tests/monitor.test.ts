import assert from "node:assert/strict";
import { test } from "node:test";
import { addressProblem, addSample, allGone, average, downTime, durationText, eventLog, looksLikeAddress, lossText, newRow, parseAddresses, pauseRow, pingSize, reportText, resumeRow, rowState, STRIP_LENGTH, sumUp, USUAL_PACKET, type MonitorRow } from "../src/monitor.ts";

const target = (name: string, host = "10.0.0.1") => ({ id: name, name, protocol: "ssh" as const, host, port: null });
type Answer = number | null | "refused";
/** One answer per second, starting at `from`. */
const play = (row: MonitorRow, answers: Answer[], from = 0, by: "ping" | "port" = "ping") => {
  const changes: string[] = [];
  answers.forEach((a, i) => {
    const step = addSample(row, { id: row.target.id, at: from + i * 1000, ok: a !== null, ms: typeof a === "number" ? a : null, by, noName: false, tooBig: false });
    row = step.row;
    if (step.change) changes.push(`${step.change}@${i}`);
  });
  return { row, changes };
};
const t = (key: string, vars: Record<string, string | number> = {}) => [key.replace("monitor.", ""), ...Object.values(vars)].join(" ");

test("one or two lost pings are no outage, the third is, from the first lost one", () => {
  const short = play(newRow(target("a")), [5, null, null, 5]);
  assert.deepEqual(short.changes, []);
  assert.equal(short.row.lost, 2);
  const long = play(newRow(target("a")), [5, null, null, null, null, 5]);
  assert.deepEqual(long.changes, ["down@3", "up@5"]);
  assert.deepEqual(long.row.outages, [{ from: 1000, to: 5000 }]);
});

test("ports are asked less often: two unanswered questions are an outage", () => {
  assert.deepEqual(play(newRow(target("a")), ["refused", null, null], 0, "port").changes, ["down@2"]);
});

test("the state tells waiting, shaky and down apart", () => {
  assert.equal(rowState(newRow(target("a"))), "waiting");
  assert.equal(rowState(play(newRow(target("a")), [null, null]).row), "waiting");
  assert.equal(rowState(play(newRow(target("a")), [1, null]).row), "shaky");
  assert.equal(rowState(play(newRow(target("a")), [null, null, null]).row), "down");
  assert.equal(rowState(play(newRow(target("a")), ["refused"]).row), "up");
});

test("sums count only measured times", () => {
  const { row } = play(newRow(target("a")), [10, "refused", 30, null]);
  assert.equal(average(row), 20);
  assert.equal(row.max, 30);
  assert.equal(lossText(row), "25");
  assert.equal(lossText({ ...row, asked: 1000, lost: 1 }), "<1");
  assert.equal(play(newRow(target("a")), Array(100).fill(1)).row.strip.length, STRIP_LENGTH);
});

test("everything gone is only said when something answered before", () => {
  const gone = play(newRow(target("a")), [1, null, null, null]).row;
  const never = play(newRow(target("b")), [null, null, null]).row;
  assert.equal(allGone([gone, gone, never]), true);
  assert.equal(allGone([never, never, never]), false);
  assert.equal(allGone([gone, gone]), false);
  assert.deepEqual(sumUp([gone, newRow(target("c"))]), { total: 2, up: 0, down: 1, paused: 0 });
});

test("the log holds both ends of an outage, the newest first", () => {
  const { row } = play(newRow(target("a")), [null, null, null, 1]);
  assert.deepEqual(eventLog([row]).map((e) => [e.kind, e.at, e.ms, e.fromStart]), [["up", 3000, 3000, true], ["down", 0, null, true]]);
});

test("the report lists outages, running ones and hosts without one", () => {
  const at = new Date(2026, 11, 24, 10, 0, 0).getTime();
  const back = play(newRow(target("core", "10.0.0.9")), [1, null, null, null, 1], at).row;
  const open = play(newRow(target("edge")), [null, null, null], at).row;
  const fine = play(newRow(target("web")), [1, 1, null, 1], at).row;
  const text = reportText([back, open, fine], at, at + 10_000, 1, USUAL_PACKET, t, "tr");
  assert.match(text, /^report_title 24\.12\.2026 10:00:00 10:00:10 dur_s 10\nreport_hosts 3 2 1\n/);
  assert.match(text, /report_host core \(10\.0\.0\.9\) 1 dur_s 3 60\n {2}10:00:01 – 10:00:04 \(dur_s 3\)/);
  assert.match(text, / {2}report_start 10:00:00 – report_open \(dur_s 10\)/);
  assert.match(text, /report_fine report_loss web 25$/);
  assert.equal(downTime(open, at + 10_000), 10_000);
});

test("durations", () => {
  assert.deepEqual([400, 61_000, 1_800_000, 3_725_000].map((ms) => durationText(ms, t)), ["dur_s 0", "dur_m 1 1", "dur_min 30", "dur_h 1 2"]);
});

test("typed addresses: IP, name, port, URL, several at once", () => {
  const read = (text: string) => parseAddresses(text).map((a) => [a.host, a.port]);
  assert.deepEqual(read(" 10.1.1.5 "), [["10.1.1.5", null]]);
  assert.deepEqual(read("Srv-01.Corp.local:8443"), [["srv-01.corp.local", 8443]]);
  assert.deepEqual(read("https://admin@fw.example.com:4443/login?x=1"), [["fw.example.com", 4443]]);
  assert.deepEqual(read("2001:db8::1 [2001:db8::2]:22"), [["2001:db8::1", null], ["2001:db8::2", 22]]);
  assert.deepEqual(read("10.1.1.5, 10.1.1.6;10.1.1.5\n8.8.8.8"), [["10.1.1.5", null], ["10.1.1.6", null], ["8.8.8.8", null]]);
  assert.deepEqual(read("printer"), [["printer", null]]);
});

test("typing mistakes and names of several words are no addresses", () => {
  for (const text of ["", "10.1.1", "10.1.1.256", "10.1.1.5:99999", "core switch", "-x", "a b.c", "x;rm -rf"]) assert.deepEqual(parseAddresses(text), [], text);
  assert.equal(looksLikeAddress("printer"), false);
  assert.equal(looksLikeAddress("10.1.1.5"), true);
});

test("typed ping sizes", () => {
  assert.deepEqual(["32", " 0 ", "65500", "65501", "", "1e3", "-1", "1.5"].map(pingSize), [32, 0, 65500, null, null, null, null, null]);
});

test("the report names an unusual packet", () => {
  const { row } = play(newRow(target("a")), [1]);
  const report = (packet: typeof USUAL_PACKET) => reportText([row], 0, 1000, 1, packet, t, "tr");
  assert.doesNotMatch(report(USUAL_PACKET), /report_packet/);
  assert.match(report({ size: 1472, dontFragment: true }), /\nreport_packet_df 1472\n/);
});

test("a pause is neither an outage nor a loss, and leaves the sum", () => {
  const up = play(newRow(target("a")), [5, 5]).row;
  const paused = pauseRow(up, 2000);
  assert.equal(rowState(paused), "paused");
  assert.deepEqual(sumUp([paused, up]), { total: 1, up: 1, down: 0, paused: 1 });
  const again = resumeRow(paused);
  assert.equal(rowState(again), "waiting");
  const { row, changes } = play(again, [5], 60000);
  assert.deepEqual([changes, row.asked, row.lost, row.outages], [[], 3, 0, []]);
});

test("a host paused while it was gone did not come back", () => {
  const paused = pauseRow(play(newRow(target("a")), [5, null, null, null]).row, 9000);
  assert.deepEqual(paused.outages, [{ from: 1000, to: 9000, cut: true }]);
  assert.deepEqual(eventLog([paused]).map((entry) => entry.kind), ["cut", "down"]);
  assert.equal(downTime(paused, 99000), 8000);
  const text = reportText([paused], 0, 99000, 1, USUAL_PACKET, t, "tr");
  assert.match(text, /report_paused a/);
  assert.match(text, /report_cut/);
  // Two lost pings after the pause are no outage yet, whatever was before it.
  assert.deepEqual(play(resumeRow(paused), [null, null], 20000).changes, []);
  const back = play(resumeRow(paused), [5], 20000);
  assert.deepEqual([back.changes, back.row.outages.length], [[], 1]);
});

test("hosts in pause do not decide whether everything is gone", () => {
  const gone = ["a", "b", "c"].map((name) => play(newRow(target(name)), [5, null, null, null]).row);
  const paused = pauseRow(play(newRow(target("d")), [5]).row, 0);
  assert.equal(allGone([...gone, paused]), true);
  assert.equal(allGone(gone.map((row) => pauseRow(row, 0))), false);
});

test("a wrong IP address and one that is not finished are told apart", () => {
  for (const text of ["10.8.0.298", "10.8.0.5, 10.8.0.298", "10,8,0,5", "300.1", "10.8.0.5.1"]) assert.equal(addressProblem(text), "broken", text);
  for (const text of ["10.", "10.8", "10.8.0."]) assert.equal(addressProblem(text), "unfinished", text);
  for (const text of ["", "10", "10.8.0.29", "10.1.1.5,10.1.1.6", "core switch", "srv.corp.local"]) assert.equal(addressProblem(text), null, text);
});
