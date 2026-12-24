import assert from "node:assert/strict";
import { test } from "node:test";
import type { ConfigKind, ConfigVersion, DailyBackup, DailyTried, DeviceReport, Tree, TreeNode } from "../src/api.ts";
import { histories, knownKinds } from "../src/configBackup.ts";
import { addToList, ALL, byFolder, changesByDay, daysAgo, dueDevices, inList, inOrder, lastResult, listed, readable, readToday, setChosen, type Marks } from "../src/configList.ts";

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
const inTree = (id: string) => tree.nodes.find((n) => n.id === id)!;
const devices = (marks: Marks, of = tree) => readable(listed(of, marks, kinds).devices, kinds);
const ids = (marks: Marks, of = tree) => devices(marks, of).map((d) => d.id);

test("nothing is read until it is chosen, and only what can be read", () => {
  assert.deepEqual(ids({}), []);
  assert.deepEqual(devices({ [ALL]: true }), [["sw1", "huawei"], ["sw2", "huawei"], ["sw3", "cisco"], ["sw4", "juniper"], ["fw", "fortigate"]].map(([id, kind]) => ({ id, kind })));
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

test("a folder brings what may be a switch, a host asked for by name is always listed", () => {
  const show = (marks: Marks) => {
    const { devices, unknown } = listed(tree, marks, kinds);
    return [devices.map((h) => h.id), unknown.map((h) => h.id)];
  };
  assert.deepEqual(show(addToList({}, tree, "kat")), [["sw3"], ["web"]]);
  assert.deepEqual(show(addToList({ kat: true }, tree, "web")), [["sw3", "web"], []]);
  // Taken out again it is not asked about either.
  assert.deepEqual(show(setChosen({ kat: true, web: true }, tree, "web", false)), [["sw3"], []]);
  // What cannot be reached with SSH is never listed.
  assert.deepEqual(show(addToList({}, tree, "izmir")), [["sw4"], []]);
  const server = { ...tree, nodes: tree.nodes.map((n) => (n.id === "web" ? { ...n, deviceKind: "linux" } : n)) } as Tree;
  assert.deepEqual(listed(server, { kat: true }, kinds).unknown, []);
});

test("adding what is there changes nothing, a folder with something taken out can be added again", () => {
  assert.equal(inList({ kat: true }, tree, inTree("kat")), true);
  assert.equal(inList({ ankara: true }, tree, inTree("kat")), true);
  assert.equal(inList({ ankara: true, sw3: false }, tree, inTree("kat")), false);
  assert.equal(inList({}, tree, inTree("sw1")), false);
  assert.equal(inList(addToList({}, tree, "sw1"), tree, inTree("sw1")), true);
  assert.deepEqual(addToList({ ankara: true, sw3: false }, tree, "ankara"), { ankara: true });
});

test("rows are grouped by folder in the order of the tree", () => {
  const groups = byFolder(tree, listed(tree, { [ALL]: true }, kinds).devices);
  assert.deepEqual(groups.map((g) => [g.folder?.id ?? null, g.path, g.hosts.map((h) => h.id)]), [["ankara", "ankara", ["sw1", "sw2"]], ["kat", "ankara \u203a kat", ["sw3"]], ["izmir", "izmir", ["sw4"]], [null, "", ["fw"]]]);
});

const at = (text: string) => new Date(text).getTime();
const secs = (text: string) => at(text) / 1000;
const NOW = at("2026-12-24T09:00:00");
const tried = (over: Partial<DailyTried>): DailyTried => ({ readAt: null, failedAt: null, problem: null, again: false, ...over });
const daily = (over: Partial<DailyBackup> = {}): DailyBackup => ({ enabled: true, marks: { [ALL]: true }, tried: {}, unseen: [], unseenProblem: false, stoppedAt: null, ...over });
const all = devices({ [ALL]: true });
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

test("the last result comes from the run on the screen, else from what is stored", () => {
  const device = (list: ConfigVersion[]) => histories(list, new Map())[0];
  const v = (id: string, taken: string, checked: string, added: number | null) => ({ ...version(id, "a", taken, added), checkedAt: secs(checked) });
  const failed = tried({ failedAt: 50, problem: "login" });
  const show = (...args: Parameters<typeof lastResult>) => {
    const r = lastResult(...args);
    return r && [r.group, r.at, r.version, r.problem];
  };
  assert.equal(show(undefined, undefined, null), null);
  const one = device([v("a1", "2026-12-24T08:00:00", "2026-12-24T08:00:00", null)]);
  assert.deepEqual(show(one, undefined, null), ["first", secs("2026-12-24T08:00:00"), "a1", null]);
  const same = device([v("a1", "2026-12-23T08:00:00", "2026-12-24T08:00:00", null)]);
  assert.deepEqual(show(same, undefined, null), ["same", secs("2026-12-24T08:00:00"), "a1", null]);
  const two = device([v("a2", "2026-12-24T08:00:00", "2026-12-24T08:00:00", 3), v("a1", "2026-12-23T08:00:00", "2026-12-23T08:00:00", null)]);
  assert.deepEqual(show(two, undefined, null), ["changed", secs("2026-12-24T08:00:00"), "a2", null]);
  // The older configuration can still be looked at.
  assert.deepEqual(show(two, failed, null), ["failed", 50, "a2", "login"]);
  const report = (over: Partial<DeviceReport>): DeviceReport => ({ state: "same", version: "a2", before: null, added: 0, removed: 0, cut: false, answer: null, error: null, problem: null, ms: 1, ...over });
  assert.deepEqual(show(two, failed, report({})), ["same", secs("2026-12-24T08:00:00"), "a2", null]);
  assert.deepEqual(show(undefined, undefined, report({ state: "timeout", version: null, problem: "cut_off" })), ["failed", null, null, "cut_off"]);
  // Stopped before its turn: what was known stays.
  assert.deepEqual(show(two, failed, report({ state: "skipped", version: null })), ["failed", 50, "a2", "login"]);
});

test("counts what was read today", () => {
  const d = daily({ tried: { sw1: tried({ readAt: secs("2026-12-24T08:00:00") }), sw2: tried({ readAt: secs("2026-12-23T08:00:00") }), gone: tried({ readAt: secs("2026-12-24T08:00:00") }) } });
  assert.equal(readToday(all, d, NOW), 1);
});

test("the kind of the last reading is better than a guess, but not than what was set", () => {
  const nodes = [node("cisco-1", null), node("cisco-2", null, { deviceKind: "cisco" } as Partial<TreeNode>), node("x", null), node("y", null)];
  const found = knownKinds({ roots: [], nodes } as unknown as Tree, nodes, { "cisco-1": "huawei", "cisco-2": "huawei", x: "juniper" });
  assert.deepEqual(Object.fromEntries(found), { "cisco-1": "huawei", "cisco-2": "cisco", x: "juniper" });
});
