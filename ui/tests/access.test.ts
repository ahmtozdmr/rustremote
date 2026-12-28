import assert from "node:assert/strict";
import { test } from "node:test";
import { bitOf, commonAccount, commonBits, masks, octal, parseOctal, toggle } from "../src/access.ts";
import { addBookmark, bookmarksFor, removeBookmark } from "../src/bookmarks.ts";

test("several files show what they share", () => {
  const bits = commonBits([{ mode: 0o644 }, { mode: 0o755 }]);
  assert.deepEqual([bitOf(bits, 0o400), bitOf(bits, 0o100), bitOf(bits, 0o020)], [true, null, false]);
  assert.equal(octal(bits), "");
  assert.equal(octal(commonBits([{ mode: 0o4755 }])), "4755");
  assert.equal(octal(commonBits([{ mode: 0o44 }])), "044");
});

test("only what was changed is sent, and mixed bits stay", () => {
  const before = commonBits([{ mode: 0o644 }, { mode: 0o755 }]);
  const after = toggle(before, 0o020);
  assert.deepEqual(masks(before, after, false), { set: 0o020, clear: 0 });
  assert.deepEqual(masks(before, before, false), { set: 0, clear: 0 });
  assert.deepEqual(masks(before, toggle(toggle(before, 0o100), 0o100), false), { set: 0, clear: 0o100 });
});

test("for a whole folder every known bit counts, but no special one", () => {
  const before = commonBits([{ mode: 0o2755 }]);
  assert.deepEqual(masks(before, before, true), { set: 0o755, clear: 0o022 });
});

test("octal input", () => {
  const now = { on: 0o4711, mixed: 0 };
  assert.equal(parseOctal("644", now)?.on, 0o4644);
  assert.equal(parseOctal("0644", now)?.on, 0o644);
  assert.equal(parseOctal("648", now), null);
  assert.equal(parseOctal("64", now), null);
});

test("owner by name, else by number", () => {
  const list = [{ id: 33, name: "www-data" }];
  assert.deepEqual([commonAccount([33, 33], list), commonAccount([1000], list), commonAccount([33, 0], list), commonAccount([null], list)], ["www-data", "1000", "", ""]);
});

test("bookmarks of the host come before those for all hosts", () => {
  let all = addBookmark([], { host: null, path: "/var/log" });
  all = addBookmark(all, { host: "a", path: "/srv" });
  all = addBookmark(all, { host: "b", path: "/opt" });
  assert.equal(addBookmark(all, { host: "a", path: "/srv" }).length, 3);
  assert.deepEqual(bookmarksFor(all, "a").map((mark) => mark.path), ["/srv", "/var/log"]);
  assert.deepEqual(bookmarksFor(all, null).map((mark) => mark.path), ["/var/log"]);
  assert.deepEqual(removeBookmark(all, { host: "a", path: "/srv" }).map((mark) => mark.path), ["/var/log", "/opt"]);
});
