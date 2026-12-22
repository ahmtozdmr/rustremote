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

test("HTML in release notes stays text", () => {
  assert.deepEqual(parseNotes("<img src=x onerror=alert(1)>"), [{ kind: "text", text: "<img src=x onerror=alert(1)>" }]);
});
