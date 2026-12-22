import assert from "node:assert/strict";
import { test } from "node:test";
import { isShareName } from "../src/shareName.ts";

test("share names", () => {
  for (const ok of ["c$", "ADMIN$", "Logs", "Ortak Dosyalar", " Logs ", "v1.2", "a".repeat(80)]) assert.ok(isShareName(ok), ok);
  for (const bad of ["", " ", ".", "..", "a..b", "c$\\Windows", "c$/x", "\\\\srv\\c$", 'a"b', "a'b", "a\nb", "a,b", "c:", "a*", "a".repeat(81)])
    assert.ok(!isShareName(bad), bad);
});
