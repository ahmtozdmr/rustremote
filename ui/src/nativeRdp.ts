import type { DisconnectKind } from "./api";

/** Why a session of the Windows RDP control is over. */
export type NativeEnd = { type: "disconnected"; reason: number; kind: DisconnectKind } | { type: "fatal"; code: number };

/** Ends the user or the server chose; everything else is shown as a failure. */
const EXPECTED: DisconnectKind[] = ["closed", "signed_out", "by_server"];

export function isFailure(end: NativeEnd): boolean {
  return end.type === "fatal" || !EXPECTED.includes(end.kind);
}

/** Dictionary key of the text for `end`. */
export function endTextKey(end: NativeEnd): string {
  return end.type === "fatal" ? "mstsc.fatal" : `mstsc.reason.${end.kind}`;
}

/** Number shown next to the text, for searching and support. */
export function endCode(end: NativeEnd): number {
  return end.type === "fatal" ? end.code : end.reason;
}

type Rect = { left: number; top: number; width: number; height: number };

const boundsOf = (rect: Rect) => ({ x: rect.left, y: rect.top, width: rect.width, height: rect.height });

/** Areas of the open menus, which the native window has to leave to the page. */
export function menuAreas(menus: Iterable<{ getBoundingClientRect(): Rect }>) {
  return [...menus].map((menu) => boundsOf(menu.getBoundingClientRect())).filter((b) => b.width > 0 && b.height > 0);
}

/**
 * Area of an element in CSS pixels plus the page's pixel ratio; the app turns
 * it into physical pixels of the window.
 */
export function placementOf(rect: Rect | undefined, scale: number, visible: boolean) {
  const bounds = rect ? boundsOf(rect) : { x: 0, y: 0, width: 1, height: 1 };
  return { bounds, scale: scale > 0 ? scale : 1, visible };
}
