import assert from "node:assert/strict";
import { test } from "node:test";
import { copyProblem, isServerRoot, serverParent, serverPath } from "../src/smbPath.ts";

const ROOT = "\\\\srv01";

test("typed paths stay on the server of the pane", () => {
  for (const [typed, path] of [
    ["", ROOT],
    ["\\\\srv01", ROOT],
    ["\\\\SRV01\\", ROOT],
    ["\\\\Srv01\\c$\\Temp\\", "\\\\srv01\\c$\\Temp"],
    ["Logs\\2026", "\\\\srv01\\Logs\\2026"],
    [" d:\\Veri Tabanı ", "\\\\srv01\\D$\\Veri Tabanı"],
    ["D:", "\\\\srv01\\D$"],
    ["//srv01/c$/x", "\\\\srv01\\c$\\x"],
  ]) assert.equal(serverPath(ROOT, typed), path, typed);
  for (const typed of ["\\\\srv02\\c$", "\\\\srv010\\c$", "\\\\", "c$\\..\\d$", "\\\\srv01\\c$\\.\\x", "\\\\?\\C:\\x", "a:b\\c", "a*"])
    assert.equal(serverPath(ROOT, typed), null, typed);
});

test("the way up ends at the shares", () => {
  assert.equal(serverParent(ROOT, "\\\\srv01\\c$\\a\\b"), "\\\\srv01\\c$\\a");
  assert.equal(serverParent(ROOT, "\\\\srv01\\c$\\a"), "\\\\srv01\\c$");
  assert.equal(serverParent(ROOT, "\\\\srv01\\c$\\"), ROOT);
  assert.equal(serverParent(ROOT, ROOT), null);
  assert.ok(isServerRoot(ROOT, "\\\\SRV01\\"));
  assert.ok(!isServerRoot(ROOT, "\\\\srv01\\c$"));
});

test("a folder is not copied into itself", () => {
  const dir = (path: string) => ({ path, is_dir: true });
  const from = "\\\\a\\c$\\x";
  assert.equal(copyProblem(from, [dir(`${from}\\d`)], "\\\\A\\C$\\x\\"), "same_folder");
  assert.equal(copyProblem(from, [dir(`${from}\\d`)], `${from}\\D\\e`), "into_itself");
  assert.equal(copyProblem(from, [dir(`${from}\\d`)], `${from}\\d`), "into_itself");
  assert.equal(copyProblem(from, [dir(`${from}\\d`)], `${from}\\d2`), null);
  assert.equal(copyProblem(from, [{ path: `${from}\\d`, is_dir: false }], `${from}\\d2`), null);
  assert.equal(copyProblem(from, [dir(`${from}\\d`)], "\\\\b\\c$\\x"), null);
});
