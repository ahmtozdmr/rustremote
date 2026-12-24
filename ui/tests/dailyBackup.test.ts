import assert from "node:assert/strict";
import { test } from "node:test";
import type { ConfigKind, ConfigVersion, DailyBackup, DailyTried, Tree, TreeNode } from "../src/api.ts";
import { histories, knownKinds } from "../src/configBackup.ts";
import { ALL, changesByDay, choiceRows, chosenDevices, daysAgo, dueDevices, inOrder, openRows, setChosen, summary, type Marks } from "../src/dailyBackup.ts";

const node = (id: string, parent: string | null, over: Partial<TreeNode> = {}): TreeNode =>
  ({ id, name: id, parent, isFolder: false, children: [], host: `10.0.0.${id.length}`, port: 22, protocol: "ssh", tags: [], ownTags: [], ...over }) as TreeNode;
const folder = (id: string, parent: string | null, children: string[]) => node(id, parent, { isFolder: true, children, host: null });
// Ankara (sw1, sw2, Kat (sw3, web)), Izmir (sw4, rdp), empty folder, fw at the top.
const tree = {
  roots: ["ankara", "izmir", "bos", "fw"],
  nodes: [
    folder("ankara", null, ["sw1", "sw2", "kat"]), node("sw1", "ankara"), node("sw2", "ankara"),
    folder("kat", "ankara", ["sw3", "web"]), node("sw3", "kat"), node("web", "kat"),
    folder("izmir", null, ["sw4", "rdp"]), node("sw4", "izmir"), node("rdp", "izmir", { protocol: "rdp" }),
    folder("bos", null, ["pc"]), node("pc", "bos"), node("fw", null),
  ],
} as unknown as Tree;
const kinds = new Map<string, ConfigKind>([["sw1", "huawei"], ["sw2", "huawei"], ["sw3", "cisco"], ["sw4", "juniper"], ["rdp", "cisco"], ["fw", "fortigate"]]);
const ids = (marks: Marks, of = tree) => chosenDevices(of, marks, kinds).map((d) => d.id);

test("nothing is read until it is chosen, and only what can be read", () => {
  assert.deepEqual(ids({}), []);
  assert.deepEqual(chosenDevices(tree, { [ALL]: true }, kinds), [["sw1", "huawei"], ["sw2", "huawei"], ["sw3", "cisco"], ["sw4", "juniper"], ["fw", "fortigate"]].map(([id, kind]) => ({ id, kind })));
});

test("a folder takes along what is in it, the nearest mark decides", () => {
  let marks = setChosen({}, tree, "ankara", true);
  assert.deepEqual(marks, { ankara: true });
  assert.deepEqual(ids(marks), ["sw1", "sw2", "sw3"]);
  marks = setChosen(marks, tree, "kat", false);
  marks = setChosen(marks, tree, "sw1", false);
  assert.deepEqual(ids(marks), ["sw2"]);
  // Back to what the folder says: no mark is left behind.
  marks = setChosen(marks, tree, "sw1", true);
  assert.deepEqual(marks, { ankara: true, kat: false });
  assert.deepEqual(setChosen(marks, tree, "ankara", false), {});
  assert.deepEqual(setChosen(setChosen({}, tree, ALL, true), tree, "izmir", false), { [ALL]: true, izmir: false });
  assert.deepEqual(setChosen({ kat: false, sw4: true }, tree, ALL, true), { [ALL]: true });
});

test("a device that is added to a chosen folder later is read too, one that is moved away is not", () => {
  const marks = { ankara: true };
  const later = { ...tree, nodes: tree.nodes.map((n) => (n.id === "sw4" ? { ...n, parent: "kat" } : n.id === "sw1" ? { ...n, parent: null } : n)) } as Tree;
  assert.deepEqual(ids(marks, later), ["sw2", "sw3", "sw4"]);
  // The folder of a team list that is away for now keeps its mark.
  assert.deepEqual(setChosen({ team: true }, tree, "fw", true), { team: true, fw: true });
});

test("the list shows folders with devices and counts them", () => {
  const rows = choiceRows(tree, { ankara: true, sw2: false }, kinds);
  assert.deepEqual(rows.map((r) => [r.id, r.depth, r.chosen, r.count]), [["", 0, 2, 5], ["ankara", 1, 2, 3], ["sw1", 2, 1, 1], ["sw2", 2, 0, 1], ["kat", 2, 1, 1], ["sw3", 3, 1, 1], ["izmir", 1, 0, 1], ["sw4", 2, 0, 1], ["fw", 1, 0, 1]]);
  assert.deepEqual(openRows(rows, new Set(["ankara", "kat"])).map((r) => r.id), ["", "ankara", "izmir", "sw4", "fw"]);
  assert.deepEqual(openRows(rows, new Set(["kat"])).map((r) => r.id), ["", "ankara", "sw1", "sw2", "kat", "izmir", "sw4", "fw"]);
});

const at = (text: string) => new Date(text).getTime();
const secs = (text: string) => at(text) / 1000;
const NOW = at("2026-12-24T09:00:00");
const tried = (over: Partial<DailyTried>): DailyTried => ({ readAt: null, failedAt: null, problem: null, again: false, ...over });
const daily = (over: Partial<DailyBackup> = {}): DailyBackup => ({ enabled: true, marks: { [ALL]: true }, tried: {}, unseen: [], unseenProblem: false, stoppedAt: null, ...over });
const all = chosenDevices(tree, { [ALL]: true }, kinds);
const due = (d: DailyBackup, now = NOW) => dueDevices(all, d, now).map((x) => x.id).sort();

test("every device is read once a day, a missed day is caught up", () => {
  assert.deepEqual(due(daily()), ["fw", "sw1", "sw2", "sw3", "sw4"]);
  assert.deepEqual(due(daily({ enabled: false })), []);
  const d = daily({
    tried: {
      sw1: tried({ readAt: secs("2026-12-24T00:01:00") }),
      sw2: tried({ readAt: secs("2026-12-23T23:59:00") }),
      sw3: tried({ readAt: secs("2026-12-10T08:00:00") }),
      // The clock was set back since then.
      sw4: tried({ readAt: secs("2027-03-01T08:00:00") }),
    },
  });
  assert.deepEqual(due(d), ["fw", "sw2", "sw3", "sw4"]);
  assert.deepEqual(due(d, at("2026-12-25T00:00:30")), ["fw", "sw1", "sw2", "sw3", "sw4"]);
});

test("a device that was not reached is tried again after an hour, a refused login on the next day", () => {
  const off = { failedAt: secs("2026-12-24T08:10:00"), problem: "unreachable" as const, again: true };
  const refused = { failedAt: secs("2026-12-24T08:10:00"), problem: "login" as const };
  const d = daily({ tried: { sw1: tried(off), sw2: tried(refused), sw3: tried({ ...refused, problem: "held" }), sw4: tried({ readAt: secs("2026-12-24T08:00:00") }), fw: tried({ readAt: secs("2026-12-24T08:00:00"), ...off }) } });
  assert.deepEqual(due(d), []);
  assert.deepEqual(due(d, at("2026-12-24T09:10:00")), ["sw1"]);
  assert.deepEqual(due(d, at("2026-12-25T00:05:00")), ["fw", "sw1", "sw2", "sw3", "sw4"]);
});

test("stopped by hand it rests for that day", () => {
  const d = daily({ stoppedAt: secs("2026-12-24T08:59:00") });
  assert.deepEqual(due(d), []);
  assert.equal(due(d, at("2026-12-25T08:00:00")).length, 5);
});

test("the first device is one whose login worked, the one that refused it comes last", () => {
  const d = daily({ tried: { sw1: tried({ failedAt: 1, problem: "login" }), sw2: tried({ failedAt: 1, problem: "held" }), sw3: tried({ failedAt: 1, problem: "unreachable", again: true }), fw: tried({ readAt: 1 }) } });
  assert.deepEqual(inOrder(all, d).map((x) => x.id), ["fw", "sw2", "sw4", "sw3", "sw1"]);
});

const version = (id: string, nodeId: string, when: string, added: number | null): ConfigVersion => ({
  id, nodeId, takenAt: secs(when), checkedAt: secs(when), stored: 1, kind: "cisco", name: nodeId, host: "10.0.0.1", complete: true, note: null, lines: 1, bytes: 1, added, removed: added,
});

test("changes are listed by the day they were noticed", () => {
  const list = [version("a3", "a", "2026-12-24T08:30:00", 2), version("b2", "b", "2026-12-24T08:31:00", 1), version("a2", "a", "2026-12-23T08:30:00", 1), version("a1", "a", "2026-11-01T08:30:00", 4), version("b1", "b", "2026-12-23T08:30:00", null)];
  const days = changesByDay(histories(list, new Map()), NOW, 30);
  assert.deepEqual(days.map((d) => [daysAgo(d.day, NOW), d.changes.map((c) => c.version.id)]), [[0, ["b2", "a3"]], [1, ["a2"]]]);
  assert.equal(changesByDay(histories(list, new Map()), NOW, 1).length, 1);
  assert.equal(daysAgo(new Date("2026-03-28T00:00:00"), at("2026-03-30T00:10:00")), 2);
});

test("the summary counts what was read today and names what needs somebody first", () => {
  const d = daily({
    tried: {
      sw1: tried({ readAt: secs("2026-12-24T08:00:00") }),
      sw2: tried({ readAt: secs("2026-12-23T08:00:00"), failedAt: secs("2026-12-24T08:00:00"), problem: "unreachable", again: true }),
      sw3: tried({ failedAt: secs("2026-12-24T08:00:00"), problem: "login" }),
      gone: tried({ failedAt: secs("2026-12-24T08:00:00"), problem: "login" }),
    },
  });
  const s = summary(all, d, NOW);
  assert.deepEqual([s.total, s.today, s.lastRead, s.problems.map((p) => [p.problem, p.again, p.devices.map((x) => x.id)])], [5, 1, secs("2026-12-24T08:00:00"), [["login", false, ["sw3"]], ["unreachable", true, ["sw2"]]]]);
  assert.deepEqual(summary([], daily(), NOW), { total: 0, today: 0, lastRead: null, problems: [] });
});

test("the kind of the last reading is better than a guess, but not than what was set", () => {
  const nodes = [node("cisco-1", null), node("cisco-2", null, { deviceKind: "cisco" } as Partial<TreeNode>), node("x", null), node("y", null)];
  const found = knownKinds({ roots: [], nodes } as unknown as Tree, nodes, { "cisco-1": "huawei", "cisco-2": "huawei", x: "juniper" });
  assert.deepEqual(Object.fromEntries(found), { "cisco-1": "huawei", "cisco-2": "cisco", x: "juniper" });
});
