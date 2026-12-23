import assert from "node:assert/strict";
import { test } from "node:test";
import { exportName, isFileName } from "../src/fileName.ts";

test("a new file's name must be one entry of the folder", () => {
  for (const good of ["notes.txt", ".env", "...", "a b", "şema.sql"]) assert.equal(isFileName(good), true, good);
  for (const bad of ["", "  ", ".", "..", "a/b", "/", "a\\b", "a\0b"]) assert.equal(isFileName(bad), false, JSON.stringify(bad));
});

test("an export is named after its folder", () => {
  assert.equal(exportName("rustremote.rustbackup", null), "rustremote.rustbackup");
  assert.equal(exportName("rustremote.rustbackup", "Şube 1"), "Şube 1-rustremote.rustbackup");
  assert.equal(exportName("a.csv", 'DMZ/Web: "x"'), "DMZ-Web- -x--a.csv");
});
