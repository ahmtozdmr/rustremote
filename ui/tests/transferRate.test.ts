import assert from "node:assert/strict";
import { test } from "node:test";
import { etaSeconds, formatSize, idleRate, percent, splitSeconds, startRate, updateRate } from "../src/transferRate.ts";

const MB = 1024 * 1024;

test("a steady transfer shows its speed and the time left", () => {
  let rate = startRate(0);
  for (let s = 1; s <= 10; s++) rate = updateRate(rate, s * 2 * MB, s * 1000);
  assert.ok(Math.abs(rate.speed! - 2 * MB) < 1);
  assert.equal(etaSeconds(rate.speed, 20 * MB, 56 * MB), 18);
});

test("one slow second only moves the speed a little, a stall forgets it", () => {
  let rate = startRate(0);
  for (let s = 1; s <= 10; s++) rate = updateRate(rate, s * MB, s * 1000);
  const dip = updateRate(rate, 10.2 * MB, 11_000);
  assert.ok(dip.speed! > 0.7 * MB && dip.speed! < MB);
  assert.equal(idleRate(rate, 15_000).speed, rate.speed);
  const stalled = idleRate(rate, 31_000);
  assert.equal(stalled.speed, null);
  assert.ok(Math.abs(updateRate(stalled, 11 * MB, 32_000).speed! - MB) < 1);
});

test("chunks that arrive every few seconds give a steady speed", () => {
  let rate = startRate(0);
  for (let s = 2; s <= 40; s += 2) {
    rate = s % 8 === 0 ? updateRate(rate, (s / 8) * MB, s * 1000) : idleRate(rate, s * 1000);
    if (rate.speed !== null) assert.ok(Math.abs(rate.speed - MB / 8) < 1);
  }
  assert.notEqual(rate.speed, null);
});

test("the average does not depend on how often it is fed", () => {
  const feed = (step: number) => {
    let rate = updateRate(startRate(0), MB, 1000);
    for (let ms = 1000 + step; ms <= 4000; ms += step) rate = updateRate(rate, MB + ((ms - 1000) / 1000) * 4 * MB, ms);
    return rate.speed!;
  };
  assert.ok(Math.abs(feed(300) - feed(1000)) < 0.001 * MB);
});

test("tiny, empty and instant files never give NaN or Infinity", () => {
  const instant = updateRate(startRate(5), 100, 5);
  assert.equal(instant.speed, null);
  assert.equal(updateRate(startRate(0), 0, 1000).speed, null);
  assert.equal(etaSeconds(null, 0, 100), null);
  assert.equal(etaSeconds(0, 0, 100), null);
  assert.equal(etaSeconds(NaN, 0, 100), null);
  assert.equal(etaSeconds(5, 100, 100), null);
  assert.equal(etaSeconds(5, 10, null), null);
  assert.equal(percent(0, 0), null);
  assert.equal(percent(5, null), null);
  assert.equal(percent(7, 5), 100);
  assert.equal(formatSize(NaN), "0 B");
});

test("sizes and durations", () => {
  assert.equal(formatSize(512), "512 B");
  assert.equal(formatSize(12.4 * MB), "12.4 MB");
  assert.equal(formatSize(48 * MB), "48.0 MB");
  assert.deepEqual(splitSeconds(134), { h: 0, m: 2, s: 14 });
  assert.deepEqual(splitSeconds(3900), { h: 1, m: 5, s: 0 });
});
