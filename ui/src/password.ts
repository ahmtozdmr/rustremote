// Password generator. Plain logic, also run by `npm --prefix ui test`.

export const KINDS = ["upper", "lower", "digits", "symbols"] as const;
export type PasswordKind = (typeof KINDS)[number];

export type PasswordOptions = Record<PasswordKind, boolean> & {
  length: number;
  /** Leave out characters that are easily mistaken for each other. */
  clear: boolean;
};

export const MIN_LENGTH = 8;
export const MAX_LENGTH = 64;
export const DEFAULTS: PasswordOptions = { length: 16, upper: true, lower: true, digits: true, symbols: true, clear: true };

const CHARACTERS: Record<PasswordKind, string> = {
  upper: "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
  lower: "abcdefghijklmnopqrstuvwxyz",
  digits: "0123456789",
  // Only signs that shells and the command lines of switches take as they are:
  // no quotes, $ ! ? & % \ and the like.
  symbols: "-_.+=:,@",
};
const ALIKE = /[0Oo1lI]/g;

/** What was stored, or typed, made valid. */
export function checkedOptions(raw: unknown): PasswordOptions {
  const given = (typeof raw === "object" && raw !== null ? raw : {}) as Partial<Record<keyof PasswordOptions, unknown>>;
  const flag = (key: PasswordKind | "clear") => (typeof given[key] === "boolean" ? given[key] : DEFAULTS[key]);
  const length = typeof given.length === "number" && Number.isFinite(given.length) ? Math.round(given.length) : DEFAULTS.length;
  const options = { length: Math.min(MAX_LENGTH, Math.max(MIN_LENGTH, length)), upper: flag("upper"), lower: flag("lower"), digits: flag("digits"), symbols: flag("symbols"), clear: flag("clear") };
  return KINDS.some((kind) => options[kind]) ? options : { ...options, lower: true };
}

/** Even number from 0 to below `n` (at most 256), from the secure random source of the system. */
function randomBelow(n: number): number {
  const limit = 256 - (256 % n);
  const byte = new Uint8Array(1);
  do crypto.getRandomValues(byte);
  while (byte[0]! >= limit);
  return byte[0]! % n;
}

/**
 * A password with at least one character of every chosen kind. It starts and ends
 * with a letter or digit, so that it is not read as an option (`-x`) or an Excel
 * formula (`=x`) and no sign at its end gets lost when it is copied by hand.
 */
export function generatePassword(raw: PasswordOptions): string {
  const options = checkedOptions(raw);
  const sets = KINDS.filter((kind) => options[kind]).map((kind) => (options.clear ? CHARACTERS[kind].replace(ALIKE, "") : CHARACTERS[kind]));
  const all = sets.join("");
  const plain = /^[A-Za-z0-9]$/;
  const edges = /[A-Za-z0-9]/.test(all);
  // Whole passwords are drawn again until one fits, so all that fit are equally likely.
  for (;;) {
    const password = Array.from({ length: options.length }, () => all[randomBelow(all.length)]!);
    if (!sets.every((set) => password.some((c) => set.includes(c)))) continue;
    if (edges && !(plain.test(password[0]!) && plain.test(password.at(-1)!))) continue;
    return password.join("");
  }
}
