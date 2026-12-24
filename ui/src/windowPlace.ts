// Place of a window that can be moved. Plain logic, also run by `npm --prefix ui test`.

/** Distance from the place where the window opened. */
export interface Offset {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

/** A window without its offset, measured from the area it may be in. */
export interface Home extends Size {
  left: number;
  top: number;
}

/** What always stays in view of a window that is pushed over an edge. */
export const GRIP = { width: 120, height: 44 };

const between = (value: number, low: number, high: number) => Math.max(low, Math.min(value, high));

/** The offset nearest to `at` that keeps the whole window in view, or its top left corner if it is larger. */
export function keepInView(at: Offset, home: Home, view: Size): Offset {
  return {
    x: between(at.x, -home.left, Math.max(-home.left, view.width - home.width - home.left)),
    y: between(at.y, -home.top, Math.max(-home.top, view.height - home.height - home.top)),
  };
}

/** The offset nearest to `at` that leaves enough of the title in view to pull the window back. */
export function keepReachable(at: Offset, home: Home, view: Size): Offset {
  const width = Math.min(GRIP.width, home.width, view.width);
  const height = Math.min(GRIP.height, home.height, view.height);
  return {
    x: between(at.x, width - home.width - home.left, view.width - width - home.left),
    y: between(at.y, -home.top, view.height - height - home.top),
  };
}
