import assert from "node:assert/strict";
import { test } from "node:test";
import { filterEntries, filterServices, memoryText, nextStep, questionText, sortServices, sudoNeed, type LinuxService } from "../src/linuxServices.ts";

const service = (name: string, more: Partial<LinuxService> = {}): LinuxService => ({ name, title: name, state: "running", start: null, system: false, protected: false, pid: 0, user: "", file: "", since: "", memory: null, failure: null, dependents: [], triggers: [], ...more });
const names = (list: LinuxService[]) => list.map((s) => s.name);
const say = (key: string, values?: Record<string, string | number>) => `${key.split(".").at(-1)}${values?.list ? `(${values.list})` : ""}`;
const at = { host: "web-01", address: "192.0.2.1" };

test("services of the system are hidden until they are asked for", () => {
  const list = [service("nginx"), service("cron", { system: true }), service("app", { state: "failed" }), service("loop", { state: "restarting" }), service("old", { state: "stopped" }), service("setup", { state: "done" })];
  assert.deepEqual(names(filterServices(list, "all", "", false)), ["nginx", "app", "loop", "old", "setup"]);
  assert.deepEqual(names(filterServices(list, "all", "cron", false)), []);
  assert.deepEqual(names(filterServices(list, "all", "cron", true)), ["cron"]);
  assert.deepEqual(names(filterServices(list, "attention", "", true)), ["app", "loop"]);
  assert.deepEqual(names(filterServices(list, "stopped", "", true)), ["app", "old"]);
  assert.deepEqual(names(sortServices([service("web-10"), service("web-2")])), ["web-2", "web-10"]);
});

test("the question names what stops too and what starts it again", () => {
  const api = service("api", { dependents: ["worker"], triggers: ["api.socket"] });
  assert.equal(questionText("stop", api, at, say), "stop\n\ndependents_stop(• worker)\n\ntriggers(api.socket)");
  assert.equal(questionText("restart", api, at, say), "restart\n\ndependents_restart(• worker)");
  assert.equal(questionText("start", api, at, say), "start");
  assert.equal(questionText("restart", service("NetworkManager"), at, say), "restart\n\naccess");
  assert.equal(questionText("stop", service("x", { dependents: ["wg-quick@wg0"] }), at, say).endsWith("access"), true);
});

test("sudo is offered only where it may help", () => {
  assert.deepEqual(["svc_denied", "sudo_password_needed", "sudo_wrong_password", "svc_sudo_denied", null].map(sudoNeed), ["offer", "ask", "wrong", null, null]);
});

test("lines of the log are found by program and text", () => {
  const line = (source: string, text: string) => ({ time: 0, level: "information" as const, source, text });
  const list = [line("api", "connection lost"), line("db", "Connection open")];
  assert.equal(filterEntries(list, "connection").length, 2);
  assert.deepEqual(filterEntries(list, "API lost"), [list[0]]);
  assert.deepEqual([nextStep(200), nextStep(1000), nextStep(5000)], [1000, 5000, null]);
});

test("memory", () => {
  assert.deepEqual([memoryText(712704), memoryText(340 * 1048576), memoryText(1.5 * 1073741824)], ["1 MB", "340 MB", "1.5 GB"]);
});
