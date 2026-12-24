import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { DEVICE_KINDS } from "../src/commands.ts";
import { configKind, deviceKinds, kindSpeaks, learnKinds, nameKind, netKind, OTHER_KIND, pageKind, rememberKinds, serverKind } from "../src/deviceKind.ts";
import { isKnownPage } from "../src/management.ts";

const node = (id: string, over: Partial<TreeNode> = {}): TreeNode =>
  ({ id, name: id, parent: null, isFolder: false, children: [], host: "10.0.0.1", port: 22, protocol: "ssh", tags: [], ownTags: [], ...over }) as TreeNode;
const treeOf = (...nodes: TreeNode[]) => ({ roots: [], nodes }) as unknown as Tree;
const kinds = (tree: Tree) => Object.fromEntries([...deviceKinds(tree)].map(([id, k]) => [id, `${k.id} ${k.from}`]));

test("names say the kind, the series before the maker", () => {
  const names: Record<string, string | null> = {
    "Cisco-Kat1": "cisco", "n9k-dc": "nexus", "Cisco Nexus 9300": "nexus", "cisco-asa1": "asa", "aruba-cx-1": "arubacx", "aruba-2930": "procurve", "hpe-dl380": null,
    "FGT-Ankara": "fortigate", "fortigate60f": "fortigate", "ALM-FortiNAC-01": OTHER_KIND, "fortianalyzer": OTHER_KIND, "sw-almaty-02": null, "alma9-web": "rhel", "pve01": "proxmox", "depo": null,
  };
  for (const [name, kind] of Object.entries(names)) assert.equal(nameKind(name), kind, name);
});

test("SSH servers that say what they are", () => {
  const servers: Record<string, string | null> = {
    "SSH-2.0-HUAWEI-1.5": "huawei", "SSH-2.0-Cisco-1.25": "cisco", "SSH-2.0-Comware-7.1.070": "comware", "SSH-2.0-mocana": "procurve", "SSH-2.0-ROSSSH": "mikrotik",
    "SSH-2.0-OpenSSH_9.2p1 Debian-2+deb12u3": "linux", "SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13": "linux", "SSH-2.0-OpenSSH_for_Windows_9.5": "windows",
    // A FortiGate, a Juniper or a Red Hat does not say.
    "SSH-2.0-1GkNO": null, "SSH-2.0-OpenSSH_7.5": null, "SSH-2.0-OpenSSH_8.7": null,
  };
  for (const [id, kind] of Object.entries(servers)) assert.equal(serverKind(id), kind, id);
});

test("a FortiNAC in a folder with FortiGates is none", () => {
  const tree = treeOf(node("f", { name: "Fortinet", isFolder: true }), node("fw1", { parent: "f" }), node("FortiNAC-KZ", { parent: "f" }));
  assert.deepEqual(kinds(tree), { f: "fortigate name", fw1: "fortigate name", "FortiNAC-KZ": "other name" });
});

test("what was set wins, then what was seen, then the name", () => {
  const tree = treeOf(
    node("sw", { name: "Cisco", isFolder: true }),
    node("srv", { parent: "sw", host: "10.0.0.9" }),
    node("moved", { parent: "sw", host: "10.0.0.10" }),
    node("set", { parent: "sw", deviceKind: "arista" }),
    node("pve01"),
    node("plain"),
  );
  assert.equal(kinds(tree).srv, "cisco name");
  rememberKinds([
    { id: "srv", host: "10.0.0.9", kind: "linux" },
    { id: "moved", host: "10.0.0.1", kind: "linux" },
    { id: "set", host: "10.0.0.1", kind: "linux" },
    { id: "pve01", host: "10.0.0.1", kind: "linux" },
    { id: "plain", host: "10.0.0.1", kind: "linux" },
  ]);
  assert.deepEqual(kinds(tree), { sw: "cisco name", srv: "linux seen", moved: "cisco name", set: "arista set", pve01: "proxmox name", plain: "linux seen" });
});

test("a kind chosen for a tool is kept, one that says the same is not", () => {
  const tree = treeOf(node("x1"), node("n9k-1"));
  learnKinds(tree, [{ id: "x1", host: "10.0.0.1", kind: "aruba" }, { id: "n9k-1", host: "10.0.0.1", kind: "cisco" }], configKind);
  assert.deepEqual(kinds(tree), { x1: "procurve seen", "n9k-1": "nexus name" });
});

test("tools only for what they can read", () => {
  for (const id of ["linux", "proxmox", "windows", "mikrotik", OTHER_KIND, "from_a_later_version", null]) assert.deepEqual([configKind(id), netKind(id)], [null, null], String(id));
  assert.deepEqual([configKind("nexus"), netKind("nexus")], ["cisco", "nexus"]);
  assert.deepEqual([configKind("arista"), netKind("arista")], [null, "arista"]);
  for (const { id } of DEVICE_KINDS) if (pageKind(id)) assert.ok(isKnownPage(pageKind(id)!), id);
});

test("commands of the kind, none of a switch on a server", () => {
  const pack = (id: string) => DEVICE_KINDS.find((k) => k.id === id)!;
  assert.equal(kindSpeaks("cisco", pack("cisco")), true);
  assert.equal(kindSpeaks("cisco", pack("nexus")), false);
  assert.equal(kindSpeaks("cisco", pack("linux")), false);
  assert.equal(kindSpeaks("proxmox", pack("cisco")), false);
  assert.equal(kindSpeaks("proxmox", pack("linux")), null);
  assert.equal(kindSpeaks(null, pack("linux")), null);
});

test("a large tree is quick", () => {
  const nodes = Array.from({ length: 5000 }, (_, i) => node(`h${i}`, { name: `srv-${i}`, parent: `f${i % 100}` }));
  const folders = Array.from({ length: 100 }, (_, i) => node(`f${i}`, { isFolder: true, name: `Saha ${i}` }));
  const start = performance.now();
  deviceKinds(treeOf(...folders, ...nodes));
  assert.ok(performance.now() - start < 1500);
});
