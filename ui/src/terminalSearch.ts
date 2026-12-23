// Search in the terminal's text. Plain logic, also run by `npm --prefix ui test`.

export interface SearchOptions {
  caseSensitive: boolean;
  regex: boolean;
}

/** A hit: string offsets, the end is not part of it. */
export interface Span {
  start: number;
  end: number;
}

/** Longer lines are cut: a pattern with nested repeats would take forever on them. */
export const MAX_LINE = 10_000;
/** Hits kept at most. */
export const MAX_HITS = 10_000;

/** The pattern to look for; null for an empty or invalid one. */
export function searchPattern(query: string, options: SearchOptions): RegExp | null {
  if (!query) return null;
  const source = options.regex ? query : query.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
  try {
    return new RegExp(source, options.caseSensitive ? "gu" : "giu");
  } catch {
    // `\-` and the like are errors with the u flag only.
    try {
      return new RegExp(source, options.caseSensitive ? "g" : "gi");
    } catch {
      return null;
    }
  }
}

/** Every hit in one line. A pattern that matches nothing at all (`a*`) gives no hit there. */
export function findSpans(line: string, pattern: RegExp): Span[] {
  const spans: Span[] = [];
  for (const m of line.slice(0, MAX_LINE).matchAll(pattern)) {
    if (m[0] !== "") spans.push({ start: m.index, end: m.index + m[0].length });
  }
  return spans;
}

export interface Position {
  row: number;
  col: number;
}

const before = (a: Position, b: Position) => a.row < b.row || (a.row === b.row && a.col < b.col);

/**
 * Index of the hit to show. `from` is the current one or, at the start, the end
 * of the text in view. Up goes to older output; both ways go round.
 */
export function nextHit(hits: Position[], from: Position, up: boolean): number {
  if (hits.length === 0) return -1;
  if (up) {
    for (let i = hits.length - 1; i >= 0; i--) if (before(hits[i], from)) return i;
    return hits.length - 1;
  }
  const at = hits.findIndex((hit) => before(from, hit));
  return at >= 0 ? at : 0;
}

/** The hit at `from`, or the first one after it: where the current hit is after new output. */
export function sameHit(hits: Position[], from: Position): number {
  const at = hits.findIndex((hit) => !before(hit, from));
  return at >= 0 ? at : hits.length - 1;
}
