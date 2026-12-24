// The looks of the UI: layout and shape, independent of the colour theme (themes.ts).
// A look is a set of switches over one interface, not a copy of it: components ask
// for a switch, never for a look by name. Plain logic, also run by `npm --prefix ui test`.

export interface Look {
  /** Stored in the settings; never rename. */
  id: string;
  /** Start page, tabs as lines in the folder's colour, states in one column of the tree. */
  fresh: boolean;
  /** Neon light on what is connected; only with dark themes. */
  glow: boolean;
  /** Bar with the main places on the left, panels apart from each other, two-line hosts. */
  cabin: boolean;
}

export const CLASSIC: Look = { id: "classic", fresh: false, glow: false, cabin: false };
const NEON: Look = { id: "neon", fresh: true, glow: true, cabin: false };

export const LOOKS: Look[] = [
  CLASSIC,
  { id: "plain", fresh: true, glow: false, cabin: false },
  NEON,
  { id: "cabin", fresh: true, glow: false, cabin: true },
  { id: "neon_cabin", fresh: true, glow: true, cabin: true },
];

/**
 * Look for a stored id. Nothing stored: whoever used the app before keeps what they
 * know, a new installation starts with neon. An id of a newer version gives the classic one.
 */
export function resolveLook(id: string | null, usedBefore: boolean): Look {
  if (id === null) return usedBefore ? CLASSIC : NEON;
  return LOOKS.find((look) => look.id === id) ?? CLASSIC;
}
