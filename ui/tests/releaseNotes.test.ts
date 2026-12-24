import assert from "node:assert/strict";
import { test } from "node:test";
import { parseNotes } from "../src/releaseNotes.ts";

test("release notes become plain lines", () => {
  assert.deepEqual(parseNotes("## New\r\n\r\n- **Update** check\n* `Esc` closes [the window](https://example.com)\n---\nPlain text"), [
    { kind: "heading", text: "New" },
    { kind: "item", text: "Update check" },
    { kind: "item", text: "Esc closes the window" },
    { kind: "text", text: "Plain text" },
  ]);
  assert.deepEqual(parseNotes(" \n\n"), []);
});

test("an indented line belongs to the item above it", () => {
  assert.deepEqual(parseNotes("- first\n  goes on\n- second\nText"), [
    { kind: "item", text: "first goes on" },
    { kind: "item", text: "second" },
    { kind: "text", text: "Text" },
  ]);
});

test("notes pasted without marks get headings and items", () => {
  const kinds = (text: string) => parseNotes(text).map((line) => line.kind);
  assert.deepEqual(kinds("Before you update\n\nSave a backup first (Settings > Backup).\nGoing back works.\nWhat's new\nSort tabs by dragging them within their group."), ["heading", "item", "item", "heading", "item"]);
  // Ordinary sentences stay as they are.
  assert.deepEqual(kinds("This version fixes one bug.\nSee the page for details."), ["text", "text"]);
  assert.deepEqual(kinds("Small fixes"), ["text"]);
});

test("HTML in release notes stays text", () => {
  assert.deepEqual(parseNotes("<img src=x onerror=alert(1)>"), [{ kind: "text", text: "<img src=x onerror=alert(1)>" }]);
});
