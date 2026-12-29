import assert from "node:assert/strict";
import { test } from "node:test";
import { filterContainers, LOG_LINES, logLines, moodOf, sortContainers, statusText, titleInGroup, type Container } from "../src/docker.ts";

const box = (name: string, more: Partial<Container> = {}): Container => ({ id: name, name, image: "app:1.0", text: "Up 3 days", state: "running", health: null, code: null, span: [3, "day"], ...more });
const say = (key: string, values?: Record<string, string | number>) => `${key.replace("docker.", "")}${values ? `(${Object.values(values).join(" ")})` : ""}`;

test("containers that need a look come first, numbers in names count", () => {
  const list = [
    box("cam-10"),
    box("cam-2"),
    box("job", { state: "exited", code: 0 }),
    box("sync", { state: "exited", code: 3 }),
    box("api", { health: "unhealthy" }),
    box("web", { health: "starting" }),
    box("mqtt", { state: "restarting", code: 1 }),
  ];
  assert.deepEqual(sortContainers(list).map((c) => c.name), ["api", "mqtt", "sync", "web", "job", "cam-2", "cam-10"]);
  assert.equal(moodOf(box("x", { state: "created", span: null })), "off");
});

test("the search looks at name and image", () => {
  const list = [box("cam-1", { image: "acme/camera:2" }), box("api")];
  assert.deepEqual(filterContainers(list, "CAM acme").map((c) => c.name), ["cam-1"]);
  assert.equal(filterContainers(list, " ").length, 2);
});

test("the status says what matters", () => {
  assert.equal(statusText(box("a"), say), "state.running, for(unit.day(3))");
  assert.equal(statusText(box("a", { state: "exited", code: 137, span: [1, "hour"] }), say), "state.exited, ago(unit.hour(1)), code(137)");
  assert.equal(statusText(box("a", { state: "exited", code: 0, span: [1, "hour"] }), say), "state.exited, ago(unit.hour(1))");
  assert.equal(statusText(box("a", { state: "restarting", code: 1, span: [2, "second"] }), say), "state.restarting, code(1)");
  assert.equal(statusText(box("a", { health: "unhealthy" }), say), "state.running, for(unit.day(3)), health.unhealthy");
  assert.equal(statusText(box("a", { state: "created", span: null }), say), "state.created");
  // A word of a newer Docker is shown as it is.
  assert.equal(statusText(box("a", { state: "other", text: "Removal In Progress", span: null }), say), "Removal In Progress");
});

test("a log begins with the lines that were typed, within what a terminal keeps", () => {
  assert.equal(logLines("100", 5000), 100);
  assert.equal(logLines(" 50 ", 5000), 50);
  assert.equal(logLines("0", 5000), 1);
  assert.equal(logLines("99999", 5000), 5000);
  for (const typed of ["", "-5", "1.5", "all"]) assert.equal(logLines(typed, 5000), LOG_LINES, typed);
});

test("in the group of its host a tab leaves the name of the host out", () => {
  assert.equal(titleInGroup("web (log) · pc-1", "pc-1"), "web (log)");
  assert.equal(titleInGroup("web (log) · pc-1", undefined), "web (log) · pc-1");
  assert.equal(titleInGroup("renamed", "pc-1"), "renamed");
});
