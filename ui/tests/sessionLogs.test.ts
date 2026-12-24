import assert from "node:assert/strict";
import { test } from "node:test";
import { groupLogs, isRecording, logHost, logLabel, nextHit, ownerGroup, segments, type LogFile, type LogNode } from "../src/sessionLogs.ts";

/** As up to 0.3.0: all in one folder, with the address only. */
const log = (host: string, started: string): LogFile => ({ name: `${started.replace(" ", "_").replaceAll(":", "-")}_${host}.log`, host, started, size: 1, device: null, part: 1, auto: false });
/** With the name of the device, in its folder. */
const named = (device: string, host: string, started = "2026-12-24 10:00:00"): LogFile => {
  const label = `${device} (${host})`;
  return { ...log(host, started), name: `${label}/${started.replace(" ", "_").replaceAll(":", "-")} ${label}.log`, device };
};
const node = (name: string, host: string | null, protocol: LogNode["protocol"] = "ssh"): LogNode => ({ name, host, isFolder: host === null, protocol });
const shown = (files: LogFile[], nodes: LogNode[]) => groupLogs(files, nodes).map((g) => [g.key, g.names, g.files.length]);

test("a host has the same name as in the log file names", () => {
  // The same cases as `sanitizes_hosts` in src-tauri/src/log_name.rs.
  assert.equal(logHost("srv-01.corp.local"), "srv-01.corp.local");
  assert.equal(logHost("fe80::1%eth0"), "fe80__1_eth0");
  assert.equal(logHost("../x/y"), ".._x_y");
  assert.equal(logHost("  "), "host");
  assert.equal(logHost("\u{1F600}a"), "_a");
  assert.equal(logHost("a".repeat(70)).length, 64);
});

test("a device has the same name as in the log file names", () => {
  // The same cases as `a_device_is_called_by_name_and_address` in src-tauri/src/log_name.rs.
  assert.equal(logLabel("Çekirdek SW-1", "10.0.0.1"), "Çekirdek SW-1 (10.0.0.1)");
  assert.equal(logLabel(' a/b:c*?"<>|\\\n ', "h"), "a_b_c_______ (h)");
  assert.equal(logLabel("kat 2 (yedek)", "COM3"), "kat 2 (yedek) (COM3)");
  assert.equal(logLabel("\u{1F600}", "h"), "_ (h)");
  assert.equal(logLabel("  ", "10.0.0.1"), "10.0.0.1");
  assert.equal(logLabel("10.0.0.1", "10.0.0.1"), "10.0.0.1");
  assert.equal(logLabel(undefined, "fe80::1"), "fe80__1");
  assert.equal(logLabel(`x${"ş".repeat(80)}`, "h"), `x${"ş".repeat(31)} (h)`);
});

test("every device has its own logs, last used first", () => {
  const nodes = [node("core", "10.0.0.2"), node("core", "10.0.0.2", "sftp"), node("core web", "10.0.0.2", "web"), node("folder", null), node("edge", "10.0.0.1")];
  const files = [named("core", "10.0.0.2"), named("edge", "10.0.0.1"), named("core", "10.0.0.2")];
  assert.deepEqual(shown(files, nodes), [["core (10.0.0.2)", ["core"], 2], ["edge (10.0.0.1)", ["edge"], 1]]);
});

test("devices with the same address are told apart by their names", () => {
  const nodes = [node("site B", "192.168.1.1"), node("site A", "192.168.1.1")];
  const files = [named("site A", "192.168.1.1"), named("site B", "192.168.1.1"), log("192.168.1.1", "2026-12-20 10:00:00")];
  // Up to 0.3.0 the name was not written: the log may be from either.
  assert.deepEqual(shown(files, nodes), [["site A (192.168.1.1)", ["site A"], 1], ["site B (192.168.1.1)", ["site B"], 1], ["192.168.1.1", ["site A", "site B"], 1]]);
});

test("logs without a name and those from before a rename belong to the only connection there", () => {
  const files = [named("old name", "10.0.0.2"), log("10.0.0.2", "2026-12-20 10:00:00")];
  assert.deepEqual(shown(files, [node("core", "10.0.0.2")]), [["core (10.0.0.2)", ["core"], 2]]);
  // With two there it is not known which one was renamed.
  assert.deepEqual(shown([files[0]!], [node("core", "10.0.0.2"), node("edge", "10.0.0.2")]), [["old name (10.0.0.2)", ["old name"], 1]]);
  assert.deepEqual(shown(files, []), [["old name (10.0.0.2)", ["old name"], 1], ["10.0.0.2", [], 1]]);
});

test("the logs of a serial port belong to the host on it", () => {
  const nodes = [node("core switch", "COM3", "serial"), node("edge", "COM4", "serial")];
  // One cable serves many devices: another name is another device.
  const files = [named("core switch", "COM3"), log("COM3_core_switch", "2026-12-20 10:00:00"), named("lab", "COM4"), log("COM4", "2026-12-20 10:00:00")];
  assert.deepEqual(shown(files, nodes), [["core switch (COM3)", ["core switch"], 2], ["lab (COM4)", ["lab"], 1], ["COM4", [], 1]]);
});

test("the logs of a host are found under its name or else its address", () => {
  const nodes = [node("site A", "192.168.1.1"), node("site B", "192.168.1.1"), node("core", "10.0.0.2")];
  const groups = groupLogs([named("site A", "192.168.1.1"), log("192.168.1.1", "2026-12-20 10:00:00")], nodes);
  assert.equal(ownerGroup({ host: "192.168.1.1", name: "site A" }, nodes, groups), "site A (192.168.1.1)");
  assert.equal(ownerGroup({ host: "192.168.1.1", name: "site B" }, nodes, groups), "192.168.1.1");
  // From the quick connection.
  assert.equal(ownerGroup({ host: "10.0.0.2" }, nodes, groups), "core (10.0.0.2)");
});

test("a line is split into plain and found parts", () => {
  assert.deepEqual(segments("link down", [[0, 4], [5, 9]]), [
    { text: "link", hit: true },
    { text: " ", hit: false },
    { text: "down", hit: true },
  ]);
  assert.deepEqual(segments("abc", []), [{ text: "abc", hit: false }]);
  assert.deepEqual(segments("", []), []);
});

test("the next hit goes round at both ends", () => {
  assert.equal(nextHit([3, 8, 20], null, 1), 3);
  assert.equal(nextHit([3, 8, 20], 8, 1), 20);
  assert.equal(nextHit([3, 8, 20], 20, 1), 3);
  assert.equal(nextHit([3, 8, 20], 3, -1), 20);
  // The current line is not a hit of the new search.
  assert.equal(nextHit([3, 8, 20], 10, 1), 20);
  assert.equal(nextHit([3, 8, 20], 10, -1), 8);
  assert.equal(nextHit([], 10, 1), null);
});

test("a log that is being written is recognised by its path", () => {
  const file = log("sw", "2026-12-24 10:00:00");
  assert.equal(isRecording(file, [`C:\\Users\\a\\logs\\${file.name}`]), true);
  assert.equal(isRecording(file, [`/data/logs/${file.name}`]), true);
  assert.equal(isRecording(file, [`/data/logs/x${file.name}`]), false);
  const inFolder = named("sw", "10.0.0.1");
  assert.equal(isRecording(inFolder, [`C:\\logs\\${inFolder.name.replace("/", "\\")}`]), true);
});
