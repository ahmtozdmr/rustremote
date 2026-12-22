import assert from "node:assert/strict";
import { test } from "node:test";
import { isFileName } from "../src/fileName.ts";

test("a new file's name must be one entry of the folder", () => {
  for (const good of ["notes.txt", ".env", "...", "a b", "şema.sql"]) assert.equal(isFileName(good), true, good);
  for (const bad of ["", "  ", ".", "..", "a/b", "/", "a\\b", "a\0b"]) assert.equal(isFileName(bad), false, JSON.stringify(bad));
});
