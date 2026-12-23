// A real lamp starting: "Light switch fluorescent flickering electric bulb BANFF" by TRP,
// https://freesound.org/people/TRP/sounds/574100/, CC0 1.0, cut to 3 seconds.
// Inlined because the CSP allows no fetch() of app files.
import soundUrl from "./assets/fluorescent.mp3?inline";

/** Time the finished sign stays lit before it fades. */
const HOLD_MS = 450;
/** The sign never covers the app longer than this, whatever happens. */
const LIMIT_MS = 8000;

/** Volume of the recording, which peaks near full scale. Quiet on purpose. */
const VOLUME = 0.14;
/** Copy of the setting: the sound starts before the settings are loaded. */
const SOUND_KEY = "rustremote.splash.sound";

let ready = false;
let shown = false;
let stopSound: (() => void) | undefined;

function leave() {
  const el = document.getElementById("splash");
  if (!el || el.classList.contains("leaving")) return;
  window.removeEventListener("keydown", skip, true);
  window.removeEventListener("pointerdown", skip, true);
  el.classList.add("leaving");
  stopSound?.();
  window.setTimeout(() => el.remove(), 400);
}

/** A key or click cuts the show short. The key still reaches the app, so a password can be typed at once. */
function skip() {
  shown = true;
  if (ready) leave();
}

/** Fluorescent lamp in step with the sign. Silent when the system blocks or lacks audio. */
async function playSound(el: HTMLElement, sign: Animation) {
  const ctx = new AudioContext();
  const volume = ctx.createGain();
  volume.gain.value = VOLUME;
  volume.connect(ctx.destination);
  let stopped = false;
  stopSound = () => {
    if (stopped) return;
    stopped = true;
    volume.gain.setTargetAtTime(0, ctx.currentTime, 0.08);
    window.setTimeout(() => void ctx.close(), 500);
  };
  const bytes = Uint8Array.from(atob(soundUrl.slice(soundUrl.indexOf(",") + 1)), (c) => c.charCodeAt(0));
  const [buffer] = await Promise.all([ctx.decodeAudioData(bytes.buffer), ctx.resume()]);
  // Opening the audio device takes a moment: join the sign where it is now.
  const at = Number(sign.currentTime ?? 0) / 1000;
  if (stopped || !el.isConnected || at >= buffer.duration) return stopSound();
  const source = ctx.createBufferSource();
  source.buffer = buffer;
  source.connect(volume);
  source.onended = () => stopSound?.();
  source.start(0, at);
}

/** Keeps the setting for the next start; turning it off also ends a sound that is playing. */
export function setSplashSound(on: boolean) {
  localStorage.setItem(SOUND_KEY, on ? "1" : "0");
  if (!on) stopSound?.();
}

/** Follows the start-up sign of index.html, which is already playing when the scripts start. */
export function startSplash() {
  const el = document.getElementById("splash");
  if (!el) return;
  window.addEventListener("keydown", skip, true);
  window.addEventListener("pointerdown", skip, true);
  window.setTimeout(leave, LIMIT_MS);
  // Without animations (reduced motion) the list is empty.
  const strikes = el.getAnimations({ subtree: true }).filter((a) => a.effect?.getComputedTiming().endTime !== Infinity);
  // The blinking cursor runs until the sign is gone, so its clock never stops early.
  const clock = el.getAnimations({ subtree: true }).find((a) => !strikes.includes(a));
  if (clock && localStorage.getItem(SOUND_KEY) !== "0") playSound(el, clock).catch(() => undefined);
  void Promise.allSettled(strikes.map((a) => a.finished)).then(() => window.setTimeout(skip, strikes.length ? HOLD_MS : 0));
}

/** The app has something to show; the sign goes away once it has lit up. */
export function endSplash() {
  ready = true;
  if (shown) leave();
}
