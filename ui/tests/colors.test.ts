import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { COLOR_NAMES, markText, markTint, tone } from "../src/colors.ts";

test("the UI draws exactly the colours the vault accepts", () => {
  const rust = readFileSync(new URL("../../crates/core/src/colors.rs", import.meta.url), "utf8");
  const list = /COLORS: &\[&str\] = &\[([^\]]*)\]/.exec(rust)?.[1] ?? "";
  assert.deepEqual([...list.matchAll(/"(\w+)"/g)].map((m) => m[1]), COLOR_NAMES);
});

test("no colour and unknown names draw nothing", () => {
  for (const name of [null, undefined, "", "mauve"]) {
    assert.equal(tone(name), null);
    assert.equal(markText(name), undefined);
    assert.equal(markTint(name), undefined);
  }
});
