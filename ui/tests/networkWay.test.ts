import assert from "node:assert/strict";
import { test } from "node:test";
import type { NetworkWay, TreeNode } from "../src/api.ts";
import { firstStop } from "../src/jump.ts";
import { wayIcon, wayText } from "../src/networkWay.ts";

const t = (key: string, vars?: Record<string, string>) => [key, ...Object.values(vars ?? {})].join(" ");
const vpn: NetworkWay = { kind: "vpn", name: "Ethernet 3", description: "TAP-Windows Adapter V9", address: "10.8.0.6" };

test("names the adapter, its device and the own address", () => {
  assert.equal(wayText(vpn, null, t), "status.way.vpn: Ethernet 3\nTAP-Windows Adapter V9\nstatus.way.own 10.8.0.6");
  assert.equal(wayText({ ...vpn, description: "" }, "gate", t), "status.way.vpn: Ethernet 3\nstatus.way.own 10.8.0.6\nstatus.way.jump gate");
  assert.equal(wayText({ ...vpn, name: "" }, null, t).split("\n")[0], "status.way.vpn: TAP-Windows Adapter V9");
  assert.equal(wayText({ kind: "no_route" }, null, t), "status.way.no_route");
});

test("this computer itself has no icon, a host without a way has one", () => {
  assert.equal(wayIcon({ kind: "this_computer" }), null);
  assert.equal(wayIcon({ kind: "no_route" }), "noWay");
  assert.equal(wayIcon(vpn), "shield");
});

test("the adapter leads to the first jump server", () => {
  const node = (id: string, jump: string | null = null) => ({ id, jump }) as TreeNode;
  const nodes = new Map([node("gate"), node("inner", "gate"), node("pc", "inner"), node("lost", "gone"), node("a", "b"), node("b", "a")].map((one) => [one.id, one]));
  const first = (id: string) => firstStop(nodes.get(id)!, nodes)?.id;
  assert.deepEqual(["gate", "inner", "pc", "lost", "a"].map(first), ["gate", "gate", "gate", undefined, undefined]);
});
