/** Time the finished sign stays lit before it fades. */
const HOLD_MS = 450;
/** The sign never covers the app longer than this, whatever happens. */
const LIMIT_MS = 8000;

let ready = false;
let shown = false;

function leave() {
  const el = document.getElementById("splash");
  if (!el || el.classList.contains("leaving")) return;
  window.removeEventListener("keydown", skip, true);
  window.removeEventListener("pointerdown", skip, true);
  el.classList.add("leaving");
  window.setTimeout(() => el.remove(), 400);
}

/** A key or click cuts the show short. The key still reaches the app, so a password can be typed at once. */
function skip() {
  shown = true;
  if (ready) leave();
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
  void Promise.allSettled(strikes.map((a) => a.finished)).then(() => window.setTimeout(skip, strikes.length ? HOLD_MS : 0));
}

/** The app has something to show; the sign goes away once it has lit up. */
export function endSplash() {
  ready = true;
  if (shown) leave();
}
