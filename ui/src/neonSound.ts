/** Sound of the start-up sign, computed instead of shipped as a recording. No DOM here: tested in Node. */

/** Seconds from the start of the animation to the end of the sound. */
export const SOUND_SECONDS = 3;

/** Overall level: loudest click about -12 dBFS, hum about -33 dBFS. */
const LEVEL = 0.25;

/** Starter clicks: time (s), strength, pitch factor. The times are the opacity peaks and starts in splash.css. */
const CLICKS: [number, number, number][] = [
  [0.205, 0.75, 1], // prompt, weak strike
  [0.4, 1, 0.94], // prompt catches
  [0.52, 0.35, 1.25], // cursor
  [0.7, 0.35, 1.18], // near arc
  [0.86, 0.4, 1.1], // far arc
  [1.175, 0.7, 1.05], // name, weak strike
  [1.37, 0.9, 0.98], // name catches
];

/** Hum of the ballast over time (s, level); follows how much of the sign is lit. */
const HUM: [number, number][] = [
  [0, 0],
  [0.15, 0],
  [0.205, 1.5],
  [0.26, 0.15],
  [0.35, 0.15],
  [0.41, 1.4],
  [0.55, 0.7],
  [0.9, 0.85],
  [1.12, 0.9],
  [1.175, 1.7],
  [1.23, 0.9],
  [1.33, 0.9],
  [1.39, 1.7],
  [1.6, 1],
  [2, 0.8],
  [SOUND_SECONDS, 0],
];

/** Mono samples in -1..1. The same rate always gives the same samples. */
export function renderNeonSound(rate: number): Float32Array<ArrayBuffer> {
  const out = new Float32Array(Math.round(SOUND_SECONDS * rate));
  let seed = 0x2f6e2b1;
  const noise = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) | 0;
    return seed / 0x80000000;
  };

  // Mains hum: twice the 50 Hz line frequency, its overtones, and gas noise in every half wave.
  // One period is computed and repeated, this runs while the app is starting.
  const overtones = [0.5, 0.42, 0.3, 0.26, 0.16, 0.2, 0.1, 0.14, 0.07, 0.1, 0.05, 0.08];
  const period = Math.round(rate / 100);
  const tone = new Float32Array(period);
  const arc = new Float32Array(period);
  for (let i = 0; i < period; i++) {
    const phase = (2 * Math.PI * i) / period;
    overtones.forEach((gain, k) => (tone[i] += 0.15 * gain * Math.sin((k + 1) * phase + k * k)));
    arc[i] = 0.3 * Math.abs(Math.sin(phase / 2)) ** 6;
  }
  let low = 0;
  for (let s = 1; s < HUM.length; s++) {
    const [t0, v0] = HUM[s - 1];
    const [t1, v1] = HUM[s];
    const from = Math.round(t0 * rate);
    const to = Math.min(Math.round(t1 * rate), out.length);
    for (let i = from; i < to; i++) {
      const before = low;
      low += (noise() - low) * 0.5;
      const level = v0 + ((v1 - v0) * (i - from)) / (to - from);
      out[i] = level * (tone[i % period] + arc[i % period] * (low - before)) * LEVEL;
    }
  }

  // Clicks: a snap of noise and the short ring of the glass and its metal caps.
  const ring: [number, number, number][] = [
    [1850, 0.4, 0.014],
    [3270, 0.5, 0.011],
    [5130, 0.35, 0.007],
    [7900, 0.2, 0.004],
  ];
  for (const [at, strength, pitch] of CLICKS) {
    const start = Math.round(at * rate);
    const length = Math.min(Math.round(0.07 * rate), out.length - start);
    for (let i = 0; i < length; i++) {
      const t = i / rate;
      let v = 0.6 * noise() * Math.exp(-t / 0.0012);
      for (const [hz, gain, decay] of ring) v += gain * Math.sin(2 * Math.PI * hz * pitch * t) * Math.exp(-t / decay);
      out[start + i] += v * strength * LEVEL * Math.min(1, t / 0.0002);
    }
  }
  return out;
}
