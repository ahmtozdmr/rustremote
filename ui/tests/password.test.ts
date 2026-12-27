import assert from "node:assert/strict";
import { test } from "node:test";
import { checkedOptions, DEFAULTS, generatePassword, KINDS, MAX_LENGTH, MIN_LENGTH, type PasswordOptions } from "../src/password.ts";

const only = (...kinds: (typeof KINDS)[number][]): PasswordOptions => ({ ...DEFAULTS, ...Object.fromEntries(KINDS.map((k) => [k, kinds.includes(k)])) });
const many = (options: PasswordOptions, n = 500) => Array.from({ length: n }, () => generatePassword(options));

test("every chosen kind is in it, at every length", () => {
  for (const length of [MIN_LENGTH, 16, MAX_LENGTH])
    for (const password of many({ ...DEFAULTS, length })) {
      assert.equal(password.length, length);
      for (const kind of [/[A-Z]/, /[a-z]/, /[0-9]/, /[^A-Za-z0-9]/]) assert.match(password, kind);
    }
});

test("no look-alikes unless asked for", () => {
  assert.doesNotMatch(many(DEFAULTS).join(""), /[0Oo1lI]/);
  const all = many({ ...DEFAULTS, clear: false }).join("");
  for (const c of "0Oo1lI") assert.ok(all.includes(c), c);
});

test("only the chosen kinds", () => {
  assert.match(many(only("digits")).join(""), /^[2-9]+$/);
  assert.match(many(only("upper", "lower")).join(""), /^[A-Za-z]+$/);
  assert.match(many(only("symbols")).join(""), /^[-_.+=:,@]+$/);
});

test("signs are never at the start or end, and none that a shell or switch reads", () => {
  for (const password of many(DEFAULTS)) {
    assert.match(password, /^[A-Za-z0-9].*[A-Za-z0-9]$/);
    assert.doesNotMatch(password, /[\s"'`$!?&%\\|;<>()*#~^]/);
  }
});

test("characters are equally likely", () => {
  const counts = new Map<string, number>();
  for (const c of many({ ...only("digits"), clear: false, length: 64 }, 1000).join("")) counts.set(c, (counts.get(c) ?? 0) + 1);
  assert.equal(counts.size, 10);
  // 6400 expected of each, standard deviation 76.
  for (const [c, n] of counts) assert.ok(Math.abs(n - 6400) < 500, `${c}: ${n}`);
});

test("stored choices are made valid", () => {
  assert.deepEqual(checkedOptions(null), DEFAULTS);
  assert.deepEqual(checkedOptions({ length: "x", upper: 1 }), DEFAULTS);
  assert.equal(checkedOptions({ length: 3 }).length, MIN_LENGTH);
  assert.equal(checkedOptions({ length: 1000 }).length, MAX_LENGTH);
  assert.ok(checkedOptions({ upper: false, lower: false, digits: false, symbols: false }).lower);
});
