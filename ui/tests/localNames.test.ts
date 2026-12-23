import assert from "node:assert/strict";
import { test } from "node:test";
import { localJoin, localName, localNamer } from "../src/localNames.ts";

test("a name from the server never leaves the folder", () => {
  for (const name of ["..\\..\\Startup\\x.exe", "../x", "..", ".", "", "C:\\x", "a:stream", "x\0"]) {
    for (const windows of [true, false]) {
      const safe = localName(name, windows);
      assert.ok(safe !== "" && safe !== "." && safe !== "..", name);
      assert.doesNotMatch(safe, windows ? /[/\\:\0]/ : /[/\0]/, name);
    }
  }
});

test("names Windows does not allow are written with %XX, others stay", () => {
  assert.equal(localName("log-12:30.txt", true), "log-12%3A30.txt");
  assert.equal(localName("log-12:30.txt", false), "log-12:30.txt");
  assert.equal(localName("end. ", true), "end%2E%20");
  assert.equal(localName("aux.conf", true), "au%78.conf");
  assert.equal(localName("console", true), "console");
  assert.equal(localName(".env", true), ".env");
  assert.equal(localName("\u015fema 1.sql", true), "\u015fema 1.sql");
});

test("names that differ only in case do not overwrite each other on Windows", () => {
  const name = localNamer(true);
  assert.deepEqual([name("", "Makefile"), name("", "makefile"), name("sub", "makefile"), name("", "A.txt"), name("", "a.txt")], ["Makefile", "makefile (2)", "makefile", "A.txt", "a (2).txt"]);
  const linux = localNamer(false);
  assert.deepEqual([linux("", "A"), linux("", "a")], ["A", "a"]);
});

test("paths are joined the way the system writes them", () => {
  assert.equal(localJoin("C:\\", "a"), "C:\\a");
  assert.equal(localJoin("C:\\x", "a"), "C:\\x\\a");
  assert.equal(localJoin("\\\\srv\\share", "a"), "\\\\srv\\share\\a");
  assert.equal(localJoin("/", "a"), "/a");
  assert.equal(localJoin("/home/u", "a"), "/home/u/a");
});
