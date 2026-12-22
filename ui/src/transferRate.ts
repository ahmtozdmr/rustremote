// Speed and remaining time of a file transfer. Plain logic, also run by `npm --prefix ui test`.

export interface Rate {
  /** Bytes per second, smoothed; null until there is something to measure. */
  speed: number | null;
  bytes: number;
  at: number;
}

/** Shorter gaps are measured together with the next one: they only add noise. */
const MIN_SAMPLE_MS = 250;
/** Time constant of the moving average. */
const SMOOTHING_MS = 3000;

/**
 * Without any news for this long the speed is unknown again. Dropped files
 * report once per 1 MB chunk, so on a slow line quiet seconds are normal.
 */
const STALL_MS = 20_000;

export function startRate(now: number): Rate {
  return { speed: null, bytes: 0, at: now };
}

/** Exponentially weighted moving average that does not depend on how often it is fed. */
export function updateRate(rate: Rate, bytes: number, now: number): Rate {
  const ms = now - rate.at;
  if (ms < MIN_SAMPLE_MS) return rate;
  const sample = (Math.max(0, bytes - rate.bytes) / ms) * 1000;
  if (rate.speed === null) return sample > 0 ? { speed: sample, bytes, at: now } : rate;
  const weight = 1 - Math.exp(-ms / SMOOTHING_MS);
  return { speed: rate.speed + (sample - rate.speed) * weight, bytes, at: now };
}

/** Called now and then between progress reports: forgets the speed of a stalled transfer. */
export function idleRate(rate: Rate, now: number): Rate {
  return now - rate.at < STALL_MS ? rate : { ...rate, speed: null, at: now };
}

/** Whole seconds left, or null when it cannot be told (yet). */
export function etaSeconds(speed: number | null, transferred: number, total: number | null): number | null {
  if (speed === null || !(speed >= 1) || total === null || transferred >= total) return null;
  const seconds = Math.ceil((total - transferred) / speed);
  return seconds <= 99 * 3600 ? seconds : null;
}

/** 0-100, or null when the size is unknown or zero. */
export function percent(transferred: number, total: number | null): number | null {
  return total ? Math.max(0, Math.min(100, (transferred / total) * 100)) : null;
}

/** Size with one steady decimal, so the text does not jump while it counts up. */
export function formatSize(bytes: number): string {
  if (!(bytes >= 1024)) return `${Math.round(bytes) || 0} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}

/** Hours, minutes and seconds of a duration. */
export function splitSeconds(seconds: number): { h: number; m: number; s: number } {
  return { h: Math.floor(seconds / 3600), m: Math.floor(seconds / 60) % 60, s: seconds % 60 };
}
