// A real lamp starting: "Light switch fluorescent flickering electric bulb BANFF" by TRP,
// https://freesound.org/people/TRP/sounds/574100/, CC0 1.0, cut to 2.85 seconds.
// Inlined because the CSP allows no fetch() of app files. The flicker in splash.css follows its clicks.
import soundUrl from "./assets/fluorescent.mp3?inline";

/** Time the finished sign stays lit before it fades. */
const HOLD_MS = 200;
/** Fade of sign and sound; the same as the transition in splash.css. */
const FADE_MS = 320;
/** The dark sign waits this long for the audio device, so that light and sound start together. */
const SOUND_WAIT_MS = 800;
/** The sign never covers the app longer than this, whatever happens. */
const LIMIT_MS = 8000;
/** Volume of the recording, which peaks near full scale. Quiet on purpose. */
const VOLUME = 0.14;
/** Copy of the setting: the sound starts before the settings are loaded. */
const SOUND_KEY = "rustremote.splash.sound";
/** The same for the sign itself; also read by public/splash-off.js. */
const SHOWN_KEY = "rustremote.splash.shown";

let ready = false;
let shown = false;
let left = false;
let gone: () => void;
/** Resolves when the sign no longer covers the app. */
export const splashGone = new Promise<void>((resolve) => (gone = resolve));
let stopSound: (() => void) | undefined;

const wait = (ms: number) => new Promise<undefined>((resolve) => window.setTimeout(() => resolve(undefined), ms));

function leave() {
  const el = document.getElementById("splash");
  if (!el || left) return;
  left = true;
  window.removeEventListener("keydown", skip, true);
  window.removeEventListener("pointerdown", skip, true);
  el.classList.add("leaving");
  stopSound?.();
  window.setTimeout(() => {
    el.remove();
    gone();
  }, FADE_MS + 80);
}

/** A key or click cuts the show short. The key still reaches the app, so a password can be typed at once. */
function skip() {
  shown = true;
  if (ready) leave();
}

/** Plays the recording and returns when its beginning is (or would have been) heard, on the clock of `performance.now()`. */
type Play = (litAt?: number) => number;

/** Resolves once the audio device really runs; never does when the system blocks sound. */
async function openSound(): Promise<Play> {
  const ctx = new AudioContext();
  const volume = ctx.createGain();
  volume.gain.value = VOLUME;
  volume.connect(ctx.destination);
  let stopped = false;
  stopSound = () => {
    if (stopped) return;
    stopped = true;
    volume.gain.setValueAtTime(VOLUME, ctx.currentTime);
    volume.gain.linearRampToValueAtTime(0, ctx.currentTime + FADE_MS / 1000);
    window.setTimeout(() => void ctx.close(), FADE_MS + 100);
  };
  const bytes = Uint8Array.from(atob(soundUrl.slice(soundUrl.indexOf(",") + 1)), (c) => c.charCodeAt(0));
  const [buffer] = await Promise.all([ctx.decodeAudioData(bytes.buffer), ctx.resume()]);
  while (ctx.currentTime === 0 && !stopped) await wait(5);

  return (litAt) => {
    const lead = 0.03;
    const heardAt = performance.now() + (lead + (ctx.outputLatency || ctx.baseLatency || 0)) * 1000;
    const offset = litAt === undefined ? 0 : Math.max(0, (heardAt - litAt) / 1000);
    if (!stopped && offset < buffer.duration) {
      const source = ctx.createBufferSource();
      source.buffer = buffer;
      source.connect(volume);
      source.onended = () => stopSound?.();
      source.start(ctx.currentTime + lead, offset);
    }
    return heardAt - offset * 1000;
  };
}

/** Starts the paused animations of the sign, together with the sound if there is one. */
async function lightUp(tubes: Animation[]) {
  const sound = localStorage.getItem(SOUND_KEY) === "0" ? undefined : openSound().catch(() => undefined);
  const play = sound && (await Promise.race([sound, wait(SOUND_WAIT_MS)]));
  const litAt = play && !left ? play() : performance.now();
  for (const tube of tubes) tube.startTime = litAt;
  // A device that opened too late joins at the point the sign has reached.
  if (!play) void sound?.then((late) => !left && late?.(litAt));
}

/** Keeps the setting for the next start; turning it off also ends a sound that is playing. */
export function setSplashSound(on: boolean) {
  localStorage.setItem(SOUND_KEY, on ? "1" : "0");
  if (!on) stopSound?.();
}

/** Keeps the setting for the next start. */
export function setSplashShown(on: boolean) {
  localStorage.setItem(SHOWN_KEY, on ? "1" : "0");
}

/** Lights the sign of index.html, which has been on screen, still dark, since before the scripts loaded. */
export function startSplash() {
  const el = document.getElementById("splash");
  if (!el) return gone();
  if (localStorage.getItem(SHOWN_KEY) === "0") {
    el.remove();
    return gone();
  }
  window.addEventListener("keydown", skip, true);
  window.addEventListener("pointerdown", skip, true);
  window.setTimeout(leave, LIMIT_MS);
  // Without animations (reduced motion) the list is empty.
  const tubes = el.getAnimations({ subtree: true });
  if (tubes.length === 0) return skip();
  void lightUp(tubes);
  const strikes = tubes.filter((a) => a.effect?.getComputedTiming().endTime !== Infinity);
  void Promise.allSettled(strikes.map((a) => a.finished)).then(() => window.setTimeout(skip, HOLD_MS));
}

/** The app has something to show; the sign goes away once it has lit up. */
export function endSplash() {
  ready = true;
  if (shown) leave();
}
