import assert from "node:assert/strict";
import { test } from "node:test";
import { renderNeonSound, SOUND_SECONDS } from "../src/neonSound.ts";

const rate = 48000;
const samples = renderNeonSound(rate);
const peak = (from: number, to: number) => samples.subarray(Math.round(from * rate), Math.round(to * rate)).reduce((m, v) => Math.max(m, Math.abs(v)), 0);

test("the start-up sound is quiet, never clips and ends in silence", () => {
  assert.equal(samples.length, SOUND_SECONDS * rate);
  assert.ok(samples.every(Number.isFinite));
  assert.ok(peak(0, SOUND_SECONDS) < 0.4);
  assert.ok(peak(0, SOUND_SECONDS) > 0.1);
  assert.equal(peak(0, 0.14), 0);
  assert.ok(peak(SOUND_SECONDS - 0.01, SOUND_SECONDS) < 0.001);
});

test("the clicks fall on the flicker of the sign", () => {
  const hum = peak(1.7, 2);
  for (const at of [0.205, 0.4, 1.175, 1.37]) assert.ok(peak(at, at + 0.01) > hum * 2.5, `click at ${at}`);
});
