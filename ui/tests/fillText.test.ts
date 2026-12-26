import assert from "node:assert/strict";
import { test } from "node:test";
import { fill } from "../src/fillText.ts";

test("one and more follow the language", () => {
  const files = "{n} {n|file|files} in {folder}";
  assert.equal(fill(files, { n: 1, folder: "a" }, "en"), "1 file in a");
  assert.equal(fill(files, { n: 0, folder: "a" }, "en"), "0 files in a");
  assert.equal(fill("{n} {n|fichier|fichiers}", { n: 0 }, "fr"), "0 fichier");
  assert.equal(fill("{n} {n|Datei|Dateien}", { n: 0 }, "de"), "0 Dateien");
  assert.equal(fill("{n} {n|archivo|archivos}", { n: 2_000_000 }, "es"), "2000000 archivos");
  assert.equal(fill("{n} {n|item|itens}", { n: 1 }, "pt"), "1 item");
});

test("what is not given stays, commands and values are not touched", () => {
  assert.equal(fill("{a} {b} {{lines=100}} {b|x|y}", { a: "{b}" }, "en"), "{b} {b} {{lines=100}} {b|x|y}");
  assert.equal(fill("{n} {n|a|}", { n: "1" }, "en"), "1 a", "one side may be empty, a number may be a text");
});
