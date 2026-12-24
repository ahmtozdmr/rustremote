import assert from "node:assert/strict";
import { test } from "node:test";
import { byHost, isRecording, logHost, logName, nextHit, segments, type LogFile } from "../src/sessionLogs.ts";

const log = (host: string, started: string): LogFile => ({ name: `${started.replace(" ", "_").replaceAll(":", "-")}_${host}.log`, host, started, size: 1 });

test("a host has the same name as in the log file names", () => {
  // The same cases as `sanitizes_hosts` in src-tauri/src/session_log.rs.
  assert.equal(logHost("srv-01.corp.local"), "srv-01.corp.local");
  assert.equal(logHost("fe80::1%eth0"), "fe80__1_eth0");
  assert.equal(logHost("../x/y"), ".._x_y");
  assert.equal(logHost("  "), "host");
  assert.equal(logHost("\u{1F600}a"), "_a");
  assert.equal(logHost("a".repeat(70)).length, 64);
});

test("logs are grouped by host, with the names of the tree, last used first", () => {
  const files = [log("10.0.0.2", "2026-12-24 10:00:00"), log("10.0.0.1", "2026-12-23 10:00:00"), log("10.0.0.2", "2026-12-22 10:00:00")];
  const nodes = [
    { name: "core", host: "10.0.0.2", isFolder: false, protocol: "ssh" as const },
    { name: "core web", host: "10.0.0.2", isFolder: false, protocol: "web" as const },
    { name: "core root", host: "10.0.0.2", isFolder: false, protocol: "ssh" as const },
    { name: "folder", host: null, isFolder: true, protocol: "ssh" as const },
  ];
  assert.deepEqual(
    byHost(files, nodes).map((g) => [g.host, g.names, g.files.length]),
    [["10.0.0.2", ["core", "core root"], 2], ["10.0.0.1", [], 1]],
  );
});

test("the logs of a serial port belong to the host on it", () => {
  assert.equal(logName("serial", "COM3", "core switch"), "COM3_core_switch");
  assert.equal(logName("serial", "COM4"), "COM4");
  assert.equal(logName("ssh", "10.0.0.1", "core"), "10.0.0.1");
  const nodes = [
    { name: "core switch", host: "COM3", isFolder: false, protocol: "serial" as const },
    { name: "edge", host: "COM3", isFolder: false, protocol: "serial" as const },
  ];
  assert.deepEqual(byHost([log("COM3_core_switch", "2026-12-24 10:00:00")], nodes).map((g) => [g.host, g.names]), [["COM3_core_switch", ["core switch"]]]);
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
});
