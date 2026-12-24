// Which SSH tabs a broadcast goes to. Plain logic, also run by `npm --prefix ui test`.

/**
 * Tabs the user left switched on; null = no choice made, every tab is a target.
 * Once there is a choice, a tab opened later has to be switched on by hand.
 */
export type Picked = ReadonlySet<string> | null;

export const isPicked = (picked: Picked, key: string): boolean => picked?.has(key) ?? true;

/** Switch one tab on or off. `open`: every open SSH tab, also those not connected at the moment. */
export function togglePick(picked: Picked, key: string, open: string[]): Picked {
  const next = new Set(picked ?? open);
  if (!next.delete(key)) next.add(key);
  return next;
}

export const pickAll = (picked: Picked, listed: string[]): Picked => picked && new Set([...picked, ...listed]);

export function pickNone(picked: Picked, listed: string[], open: string[]): Picked {
  return new Set([...(picked ?? open)].filter((key) => !listed.includes(key)));
}

/** Forget closed tabs; the choice starts again once no tab is left. */
export function withoutClosed(picked: Picked, open: string[]): Picked {
  if (!picked || open.length === 0) return null;
  const left = [...picked].filter((key) => open.includes(key));
  return left.length === picked.size ? picked : new Set(left);
}
