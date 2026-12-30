import assert from "node:assert/strict";
import { test } from "node:test";
import type { TreeNode } from "../src/api.ts";
import { createEscapeStack, ESC } from "../src/escapeStack.ts";
import { fold, fuzzyScore, hostCounts, matchParts, paletteScore, searchNodes, shortNote } from "../src/search.ts";

function node(id: string, name: string, extra: Partial<TreeNode> = {}): TreeNode {
  return {
    id, name, parent: null, isFolder: false, children: [], host: null, port: null, protocol: "ssh", username: null,
    hasCredential: false, sftpBadge: false, expanded: false, icon: null, isFavorite: false, panel: null, color: null, ownColor: false, management: null, managementUrl: null, ownManagement: false, tags: [], ownTags: [], description: null, ...extra,
  };
}

test("search ignores case and treats every Turkish i alike", () => {
  for (const text of ["LINUX", "linux", "Linux", "L\u0130NUX", "l\u0131nux"]) {
    assert.equal(fold(text), "linux");
    for (const query of ["linux", "LINUX", "L\u0130NUX", "l\u0131n"]) assert.equal(fuzzyScore(query, text), 0, `${query} in ${text}`);
  }
  assert.equal(fold("\u015e\u0130\u015eL\u0130 \u00c7\u00d6\u011e\u00dc"), "sisli cogu");
  assert.equal(fuzzyScore("lnx", "LINUX") !== null, true);
  assert.equal(fuzzyScore("xyz", "LINUX"), null);
});

test("quick search finds hosts by name or address and folders by name", () => {
  const nodes = [
    node("f", "Linux Servers", { isFolder: true }),
    node("a", "db-linux", { parent: "f" }),
    node("b", "LINUX-01", { parent: "f", host: "192.0.2.7" }),
    node("c", "router", { host: "192.0.2.1" }),
  ];
  const ids = (q: string) => searchNodes(nodes, q).map((n) => n.id);
  assert.deepEqual(ids("linux"), ["b", "f", "a"]);
  assert.deepEqual(ids("192.0.2"), ["b", "c"]);
  assert.deepEqual(ids("  "), []);

  const tagged = [
    node("f", "Site", { isFolder: true, tags: ["Ceph"], ownTags: ["Ceph"] }),
    node("sub", "Sub", { isFolder: true, tags: ["Ceph"] }),
    node("a", "pve1", { tags: ["Ceph"] }),
    node("b", "ceph-test"),
  ];
  assert.deepEqual(searchNodes(tagged, "ceph").map((n) => n.id), ["b", "f", "a"]);
  assert.deepEqual(searchNodes(tagged, "#ceph").map((n) => n.id), ["f", "a"]);
  assert.deepEqual(searchNodes(tagged, "#"), []);
});

test("quick search finds hosts by their description, after every other match", () => {
  const nodes = [
    node("a", "sw-12", { host: "192.0.2.5", description: "\u0130stanbul depo, 2. kat" }),
    node("b", "depo-01"),
    node("c", "x", { description: null }),
  ];
  assert.deepEqual(searchNodes(nodes, "depo").map((n) => n.id), ["b", "a"]);
  assert.deepEqual(searchNodes(nodes, "istanbul").map((n) => n.id), ["a"]);
  assert.deepEqual(searchNodes(nodes, "#depo"), []);
});

test("the palette takes a description only as written, behind the names", () => {
  assert.equal(paletteScore("kat", "sw-12", "2. kat")! > paletteScore("s2", "sw-12", "")!, true);
  assert.equal(paletteScore("dk", "sw-12", "depo, 2. kat"), null);
  assert.equal(paletteScore("sw", "sw-12", undefined), 0);
});

test("a long description is cut for a tooltip", () => {
  assert.equal(shortNote("  one\ntwo "), "one\ntwo");
  assert.equal(shortNote(null), "");
  const cut = shortNote("\u{1F600}".repeat(500));
  assert.equal([...cut].length, 301);
  assert.equal(cut.endsWith("\u{1F600}\u2026"), true);
});

test("folder counts include subfolders", () => {
  const counts = hostCounts([
    node("top", "Top", { isFolder: true }),
    node("sub", "Sub", { isFolder: true, parent: "top" }),
    node("empty", "Empty", { isFolder: true }),
    node("1", "a", { parent: "top" }),
    node("2", "b", { parent: "sub" }),
    node("3", "c"),
  ]);
  assert.deepEqual([...counts].sort(), [["empty", 0], ["sub", 1], ["top", 2]]);
});

test("Esc closes one layer: highest level first, newest within a level", () => {
  const stack = createEscapeStack();
  const log: string[] = [];
  stack.push(ESC.tree, () => void log.push("tree"));
  let query = "x";
  stack.push(ESC.search, () => {
    if (!query) return false;
    query = "";
    log.push("search");
  });
  stack.push(ESC.dialog, () => void log.push("settings"));
  const closeDialog = stack.push(ESC.dialog, () => {
    log.push("dialog");
    closeDialog();
  });
  const closeMenu = stack.push(ESC.menu, () => {
    log.push("menu");
    closeMenu();
  });
  assert.equal(stack.run(), true);
  stack.run();
  stack.run();
  assert.deepEqual(log, ["menu", "dialog", "settings"]);

  const lower = createEscapeStack();
  lower.push(ESC.search, () => false);
  assert.equal(lower.run(), false);
});

test("the typed text is marked in a result, whatever its case and accents", () => {
  const shown = (text: string, query: string) => matchParts(text, query).map((p) => (p.hit ? `[${p.text}]` : p.text)).join("");
  assert.equal(shown("db-linux-LINUX", "Linux"), "db-[linux]-[LINUX]");
  assert.equal(shown("192.0.2.17", "192.0.2.1"), "[192.0.2.1]7");
  assert.equal(shown("L\u0130NUX \u015eube", "linux s"), "[L\u0130NUX \u015e]ube");
  assert.equal(shown("S\u0327ube 1", "sube"), "[S\u0327ube] 1");
  assert.equal(shown("#Ceph", "#ceph"), "#[Ceph]");
  for (const query of ["", "  ", "#", "xyz"]) assert.equal(shown("router", query), "router");
  assert.equal(shown("", "a"), "");
});
