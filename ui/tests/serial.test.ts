import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { dueHosts, folderHealth, hostSum } from "../src/hostCheck.ts";
import { BAUDS, comPort, DEFAULT_LINE, lineText, protocolTag } from "../src/serial.ts";

test("a line is written as in the manuals", () => {
  assert.equal(lineText(DEFAULT_LINE), "9600 8N1");
  assert.equal(lineText({ baud: 115200, data_bits: 7, parity: "even", stop_bits: 2, flow: "software" }), "115200 7E2 XON/XOFF");
  assert.ok(BAUDS.includes(DEFAULT_LINE.baud));
  assert.equal(protocolTag("serial"), "COM");
  assert.equal(protocolTag("ssh"), "SSH");
});

test("only a port name is taken for a port", () => {
  assert.equal(comPort(" com3: "), "COM3");
  assert.equal(comPort("COM12"), "COM12");
  for (const host of ["com", "com3.example.com", "company", "admin@com3", "COM3:22", "10.0.0.5"]) assert.equal(comPort(host), null, host);
});

test("serial hosts are not checked over the network", () => {
  const node = (id: string, protocol: string, host: string) => ({ id, parent: "f", isFolder: false, children: [], protocol, host, port: null }) as unknown as TreeNode;
  const folder = { id: "f", parent: null, isFolder: true, children: ["a", "b"], host: null } as unknown as TreeNode;
  const nodes = [folder, node("a", "ssh", "10.0.0.1"), node("b", "serial", "COM3")];
  assert.deepEqual(dueHosts(nodes, ["a", "b"], new Map(), 1000, 0).map((n) => n.id), ["a"]);
  assert.equal(folderHealth(nodes, {}).get("f")?.total, 1);
  assert.equal(hostSum(nodes.slice(1), {}).total, 1);
});
