import assert from "node:assert/strict";
import { test } from "node:test";
import { mayBeWindows } from "../src/deviceKind.ts";
import { filterEvents, filterServices, needsLook, questionText, sortServices, splitServices, startsToAsk, type ServerEvent, type ServiceStart, type WindowsService } from "../src/windowsServer.ts";

const service = (name: string, state: WindowsService["state"] = "running", title = name): WindowsService => ({ name, title, state, pid: 0, exit_code: 0 });
const starts = (...list: [string, ServiceStart["start"], boolean?][]) => new Map(list.map(([name, start, triggered = false]) => [name, { name, start, triggered, system: false }]));
const say = (key: string, values?: Record<string, string | number>) => `${key.replace("winsrv.confirm.", "")}${values?.list ? `(${values.list})` : ""}`;

test("only automatic services that should run need a look", () => {
  const known = starts(["a", "automatic"], ["b", "delayed"], ["c", "automatic", true], ["d", "manual"], ["e", "disabled"], ["f", null]);
  const list = ["a", "b", "c", "d", "e", "f", "unknown"].map((name) => service(name, "stopped"));
  assert.deepEqual(filterServices(list, "attention", "", known).map((s) => s.name), ["a", "b"]);
  assert.equal(needsLook(service("a"), known), false);
});

test("the list is by name and can be searched by both names", () => {
  const list = [service("Spooler", "running", "Print Spooler"), service("W32Time", "stopped", "Windows Time"), service("Dhcp", "paused", "DHCP Client")];
  assert.deepEqual(sortServices(list).map((s) => s.name), ["Dhcp", "Spooler", "W32Time"]);
  assert.deepEqual(filterServices(list, "all", "time w32", new Map()).map((s) => s.name), ["W32Time"]);
  assert.deepEqual(filterServices(list, "running", "", new Map()).map((s) => s.name), ["Spooler", "Dhcp"]);
  assert.deepEqual(filterServices(list, "stopped", "", new Map()).map((s) => s.name), ["W32Time"]);
});

test("services of Windows are told apart once they were asked", () => {
  const list = [service("Spooler"), service("db"), service("new")];
  const known = starts(["Spooler", "automatic"], ["db", "automatic"]);
  known.set("Spooler", { ...known.get("Spooler")!, system: true });
  const { installed, system } = splitServices(list, known);
  assert.deepEqual([installed.map((s) => s.name), system.map((s) => s.name)], [["db"], ["Spooler"]]);
});

test("start types are asked first where they matter", () => {
  const list = [service("a"), service("b", "stopped"), service("c", "stopped")];
  assert.deepEqual(startsToAsk(list, starts(["c", "manual"])), ["b", "a"]);
});

test("the question names what else stops and what may cut the way", () => {
  const at = { host: "srv", address: "192.0.2.1" };
  assert.equal(questionText("restart", service("Spooler"), [], at, say), "restart");
  assert.equal(questionText("stop", service("db"), [service("api", "running", "Api")], at, say), "stop\n\ndependents_stop(• Api)");
  assert.equal(questionText("stop", service("TermService"), [], at, say), "stop\n\naccess");
  assert.equal(questionText("restart", service("x"), [service("Netlogon")], at, say), "restart\n\ndependents_restart(• Netlogon)\n\naccess");
  assert.equal(questionText("start", service("TermService", "stopped"), [], at, say), "start");
});

test("events are found by source, number and text", () => {
  const event = (id: number, source: string): ServerEvent => ({ time: "2026-01-01T00:00:00Z", level: "error", source, id });
  const list = [event(7031, "Service Control Manager"), event(41, "Kernel-Power")];
  const texts: Record<number, string | null> = { 7031: "Print Spooler ended", 41: null };
  const found = (query: string) => filterEvents(list, query, (e) => texts[e.id]).map((e) => e.id);
  assert.deepEqual(found("spooler 7031"), [7031]);
  assert.deepEqual(found("KERNEL"), [41]);
  assert.deepEqual(found(""), [7031, 41]);
});

test("the window is offered for Windows and for unknown RDP hosts", () => {
  assert.equal(mayBeWindows("windows", "ssh"), true);
  assert.equal(mayBeWindows(null, "rdp"), true);
  assert.equal(mayBeWindows(null, "ssh"), false);
  assert.equal(mayBeWindows("linux", "rdp"), false);
});
