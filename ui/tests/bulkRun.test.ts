import assert from "node:assert/strict";
import { test } from "node:test";
import type { HostResult, Tree, TreeNode } from "../src/api.ts";
import { canRun, looksLikeDevice, modeFor, outcomeOf, repeated, sameOutput, shortText, toCsv } from "../src/bulkRun.ts";

const node = (id: string, over: Partial<TreeNode> = {}): TreeNode =>
  ({ id, name: id, parent: null, isFolder: false, children: [], host: "10.0.0.1", port: 22, protocol: "ssh", tags: [], ownTags: [], ...over }) as TreeNode;
const result = (over: Partial<HostResult> = {}): HostResult => ({ state: "done", code: 0, text: "", truncated: false, shell: false, question: null, error: null, ms: 1, ...over });

test("only SSH hosts with an address get a command", () => {
  assert.ok(canRun(node("a")));
  for (const over of [{ protocol: "rdp" }, { protocol: "sftp" }, { host: " " }, { isFolder: true }] as Partial<TreeNode>[]) assert.ok(!canRun(node("a", over)));
});

test("switches and firewalls are known by name, folder or tag", () => {
  const folder = node("f", { name: "Huawei CE6800", isFolder: true });
  const nodes = [node("sw", { parent: "f" }), node("fw", { tags: ["FortiGate"] }), node("cisco-01"), node("pve01"), node("web")];
  const tree = { roots: [], nodes: [folder, ...nodes] } as Tree;
  assert.deepEqual([...looksLikeDevice(tree, nodes)], ["sw", "fw", "cisco-01"]);
  const more = ["Arista-1", "aruba-kat2", "h3c-01", "icx-03", "mikrotik-1", "HPE DL380", "dell-r740", "windows-1"].map((id) => node(id));
  assert.deepEqual([...looksLikeDevice({ roots: [], nodes: more } as Tree, more)], ["Arista-1", "aruba-kat2", "h3c-01", "icx-03"]);
  assert.equal(modeFor("auto", true), "shell");
  assert.equal(modeFor("auto", false), "auto");
  assert.equal(modeFor("exec", true), "exec");
});

test("a second entry of one address is found", () => {
  const at = (id: string, host: string, port = 22) => ({ id, host, port });
  assert.deepEqual([...repeated([at("a", "PVE1"), at("b", "pve1 "), at("c", "pve1", 2222), at("d", "pve2")])], ["b"]);
});

test("what a result means", () => {
  assert.equal(outcomeOf(result()), "ok");
  assert.equal(outcomeOf(result({ code: 3 })), "failed");
  assert.equal(outcomeOf(result({ code: null, shell: true, text: "Version 1" })), "ok");
  for (const text of ["% Invalid input detected at '^' marker.", "x\nError: Unrecognized command found at '^' position.", "Unknown command: shw", "Command fail. Return code -61"])
    assert.equal(outcomeOf(result({ code: null, shell: true, text })), "failed", text);
  // An exit code is worth more than words in the output.
  assert.equal(outcomeOf(result({ text: "Error: 0 found" })), "ok");
  for (const state of ["timeout", "stopped", "question", "closed"] as const) assert.equal(outcomeOf(result({ state, code: null })), "unsure");
  for (const state of ["error", "skipped", "no_prompt"] as const) assert.equal(outcomeOf(result({ state, code: null })), "none");
});

test("the short text of an error is its last line", () => {
  const r = result({ text: "\nreading\n  not found\n" });
  assert.equal(shortText(r, "ok"), "reading");
  assert.equal(shortText(r, "failed"), "not found");
  assert.equal(shortText(result(), "ok"), "");
});

test("same outputs are put together, hosts it never reached are not", () => {
  const rows = [
    { id: "a", result: result({ text: "7.4 \n" }) },
    { id: "b", result: result({ text: "7.2" }) },
    { id: "c", result: result({ text: "7.2" }) },
    { id: "d", result: result({ state: "error" }) },
    { id: "e", result: null },
  ];
  assert.deepEqual(sameOutput(rows).map((g) => [g.text, g.rows.map((r) => r.id)]), [["7.2", ["b", "c"]], ["7.4", ["a"]]]);
});

test("the file for Excel quotes and has no formulas", () => {
  assert.equal(toCsv([["a", 'x "y"\nz', "=1+1", "-rw-r--r--"]]), '\ufeffa,"x ""y""\nz",\'=1+1,\'-rw-r--r--\r\n');
});
