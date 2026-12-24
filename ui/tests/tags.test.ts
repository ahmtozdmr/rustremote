import assert from "node:assert/strict";
import { test } from "node:test";
import type { Tree, TreeNode } from "../src/api.ts";
import { hasPart, plainAddress, smartHosts, togglePart } from "../src/smartFolder.ts";
import { draftTags, knownTags, splitTags, tagKey } from "../src/tags.ts";

function node(id: string, extra: Partial<TreeNode> = {}): TreeNode {
  return {
    id, name: id, parent: null, isFolder: false, children: [], host: null, port: null, protocol: "ssh", username: null,
    hasCredential: false, sftpBadge: false, expanded: false, icon: null, isFavorite: false, panel: null, color: null, ownColor: false, management: null, managementUrl: null, ownManagement: false,
    tags: [], ownTags: [], description: null, ...extra,
  };
}

const tree: Tree = {
  roots: ["AKM", "fw"],
  nodes: [
    node("fw", { protocol: "web", host: "https://admin@10.20.0.1:8443/login", tags: ["Forti", "\u015eube"] }),
    node("AKM", { isFolder: true, children: ["pve1", "pve2", "web-01", "dc"] }),
    node("pve2", { parent: "AKM", host: "10.20.1.10", tags: ["proxmox", "Ceph"] }),
    node("pve1", { parent: "AKM", host: "10.20.1.1", tags: ["proxmox"] }),
    node("web-01", { parent: "AKM", host: "110.20.1.1", tags: ["proxmox-test"] }),
    node("dc", { parent: "AKM", protocol: "rdp", host: "dc.firma.local" }),
  ],
};
const find = (query: string) => smartHosts(tree, [query])[0]!.map((n) => n.id).join(" ");

test("a rule finds hosts by protocol, tag and address, in the order of the tree", () => {
  assert.equal(find("SSH + proxmox + 10.20.*"), "pve1 pve2");
  assert.equal(find("ssh"), "pve1 pve2 web-01");
  assert.equal(find("web"), "fw", "the protocol, not the name");
  assert.equal(find("*web*"), "web-01");
  assert.equal(find("#PROXMOX"), "pve1 pve2");
  assert.equal(find("#proxmox*"), "pve1 pve2 web-01");
  assert.equal(find("#\u015fube"), "fw");
  assert.equal(find("/akm + rdp | #ceph"), "pve2 dc");
  assert.equal(find("firma"), "dc");
});

test("addresses do not match by accident", () => {
  assert.equal(find("10.20.1.1"), "pve1");
  assert.equal(find("10.20.1."), "pve1 pve2");
  assert.equal(find("10.20.*"), "pve1 pve2 fw");
  assert.equal(find("10.20.1.0/24"), "pve1 pve2");
  assert.equal(find("10.20.1.8/29"), "pve2");
  assert.equal(find("0.0.0.0/0"), "pve1 pve2 web-01 fw");
  assert.equal(find("10.20.1.1/40"), "");
  assert.equal(plainAddress("https://[2001:DB8::1]:8443/x"), "2001:db8::1");
  assert.equal(plainAddress("2001:db8::1"), "2001:db8::1");
  assert.equal(plainAddress("Host.Local:22"), "host.local");
});

test("exceptions work, and an unfinished rule finds nothing", () => {
  assert.equal(find("proxmox + -#ceph"), "pve1");
  assert.equal(find("!ssh"), "dc fw");
  for (const query of ["", " + ", "#", "-", "|", "-#", "/"]) assert.equal(find(query), "", query);
  assert.equal(find("ssh + "), find("ssh"));
  assert.equal(find("a.c (["), "");
});

test("buttons add and remove parts of a rule", () => {
  assert.equal(togglePart("", "ssh"), "ssh");
  assert.equal(togglePart("ssh", "#ceph"), "ssh + #ceph");
  assert.equal(togglePart("SSH + #ceph", "ssh"), "#ceph");
  assert.equal(hasPart("SSH + x", "ssh"), true);
});

test("typed tags are cleaned like in the backend", () => {
  assert.deepEqual(splitTags(" #AKM  Kat 2, akm kat 2;x |*"), ["AKM Kat 2", "x"]);
  assert.deepEqual(draftTags({ tags: ["Ceph"], text: "ceph, new" }), ["Ceph", "new"]);
  assert.equal(tagKey("L\u0130NUX"), "linux");
  const nodes = [node("a", { ownTags: ["b", "Ceph"] }), node("b", { ownTags: ["ceph"] })];
  assert.deepEqual(knownTags(nodes), ["Ceph", "b"]);
});
