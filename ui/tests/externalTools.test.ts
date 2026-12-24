import assert from "node:assert/strict";
import { test } from "node:test";
import { insertAt, TOOL_SAMPLES, TOOL_VARIABLES } from "../src/externalTools.ts";

test("samples use only variables that exist", () => {
  for (const { name, args } of TOOL_SAMPLES) {
    const used = [...args.matchAll(/\{\{([a-z]+)(?:=[^}]*)?\}\}/g)].map((m) => m[1]);
    assert.ok(used.length > 0, name);
    for (const variable of used) assert.ok((TOOL_VARIABLES as readonly string[]).includes(variable!), `${name}: ${variable}`);
  }
});

test("a variable goes to the cursor or replaces the selection", () => {
  assert.deepEqual(insertAt("-p  x", 3, 3, "{{port}}"), { value: "-p {{port}} x", cursor: 11 });
  assert.deepEqual(insertAt("abc", 1, 2, "-"), { value: "a-c", cursor: 2 });
});
