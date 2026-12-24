import assert from "node:assert/strict";
import { test } from "node:test";
import { chooseUnknown, converted, targetOf, unknownChoice, type PortGroup } from "../src/importPorts.ts";

const group = (port: number, hosts: number, known: boolean, target: PortGroup["target"] = "ssh"): PortGroup => ({ port, hosts, known, target, names: [] });
const groups = [group(4001, 120, false), group(23, 3, false), group(22, 300, true), group(3389, 20, true, "rdp")];

test("one choice covers every unknown port and leaves the known ones", () => {
  const choices = chooseUnknown(groups, { 3389: "vnc" }, "https");
  assert.deepEqual(choices, { 3389: "vnc", 4001: "https", 23: "https" });
  assert.equal(targetOf(groups[2], choices), "ssh");
  assert.equal(targetOf(groups[3], choices), "vnc");
});

test("the common choice is empty while the unknown ports differ", () => {
  assert.equal(unknownChoice(groups, {}), "ssh");
  assert.equal(unknownChoice(groups, { 23: "rdp" }), "");
  assert.equal(unknownChoice(groups, { 23: "rdp", 4001: "rdp" }), "rdp");
});

test("the result adds up the hosts per protocol, the largest first", () => {
  assert.deepEqual(converted(groups), [
    { target: "ssh", hosts: 423, ports: [4001, 23, 22] },
    { target: "rdp", hosts: 20, ports: [3389] },
  ]);
});
