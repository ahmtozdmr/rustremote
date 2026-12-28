// What the window for permissions and owner asks the server to change. Plain logic, also run by `npm --prefix ui test`.
import type { Account, EntryAccess } from "./api";

export const SPECIAL = 0o7000;
export const ALL_BITS = 0o7777;

/** `null`: not the same for all the files. */
export type Bit = boolean | null;

/** Bits that all files have, and those where they differ. */
export function commonBits(entries: Pick<EntryAccess, "mode">[]): { on: number; mixed: number } {
  let all = ALL_BITS;
  let some = 0;
  for (const { mode } of entries) {
    all &= mode ?? 0;
    some |= mode ?? 0;
  }
  return entries.length === 0 ? { on: 0, mixed: 0 } : { on: all, mixed: some & ~all };
}

export interface Bits {
  on: number;
  /** Left as they are in every file. */
  mixed: number;
}

export const bitOf = ({ on, mixed }: Bits, bit: number): Bit => (mixed & bit ? null : (on & bit) !== 0);

/** A click: a bit that differs is given first. */
export const toggle = ({ on, mixed }: Bits, bit: number): Bits => (mixed & bit ? { on: on | bit, mixed: mixed & ~bit } : { on: on ^ bit, mixed });

/** `755`, `4755`; empty while some bits differ. */
export const octal = ({ on, mixed }: Bits): string => (mixed ? "" : on.toString(8).padStart(3, "0"));

/** Three or four octal digits; three leave the special bits alone. */
export function parseOctal(text: string, now: Bits): Bits | null {
  if (!/^[0-7]{3,4}$/.test(text)) return null;
  const value = parseInt(text, 8);
  return text.length === 4 ? { on: value, mixed: 0 } : { on: value | (now.on & SPECIAL), mixed: now.mixed & SPECIAL };
}

/**
 * The masks to send. For everything in a folder each bit that is not mixed counts,
 * because what is inside may differ from the folder; the special bits never go there.
 */
export function masks(before: Bits, after: Bits, recursive: boolean): { set: number; clear: number } {
  const known = ALL_BITS & ~after.mixed;
  const wanted = recursive ? known & ~SPECIAL : known & ((before.on ^ after.on) | before.mixed);
  return { set: after.on & wanted, clear: ~after.on & wanted & ALL_BITS };
}

/** Name of an account that all files share, else its number; empty where they differ or it is not known. */
export function commonAccount(ids: (number | null)[], list: Account[]): string {
  const [first] = ids;
  if (first === undefined || first === null || ids.some((id) => id !== first)) return "";
  return list.find((account) => account.id === first)?.name ?? String(first);
}
