// Place of a window that can be moved. Plain logic, also run by `npm --prefix ui test`.

/** Distance from the place where the window opened. */
export interface Offset {
  x: number;
  y: number;
}

const within = (value: number, start: number, size: number, space: number) => Math.max(-start, Math.min(value, space - size - start));

/** The offset nearest to `at` that keeps the window on the screen. `home` is its box without an offset. */
export function keepInView(at: Offset, home: { left: number; top: number; width: number; height: number }, view: { width: number; height: number }): Offset {
  return { x: within(at.x, home.left, home.width, view.width), y: within(at.y, home.top, home.height, view.height) };
}
