export interface Point {
  screenX: number;
  screenY: number;
}

/**
 * Lets the pointer choose a row only when it has really moved. A list that
 * opens, changes or scrolls under a resting pointer also sends mouse events
 * (WebView2 enter events, WebKitGTK move events too), always at the same place.
 */
export class PointerPick {
  private x = NaN;
  private y = NaN;

  /** The list came under the pointer, or the pointer came into the list. */
  enter(e: Point) {
    this.x = e.screenX;
    this.y = e.screenY;
  }

  /** Whether this mouse move is a real one. */
  moved(e: Point): boolean {
    const real = !Number.isNaN(this.x) && (e.screenX !== this.x || e.screenY !== this.y);
    this.enter(e);
    return real;
  }
}
