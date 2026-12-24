import { useCallback, useEffect, useRef, useState } from "react";
import { dropIndex, isDrag } from "./tabOrder";

/** A tab being dragged inside its group. */
export interface TabDrag {
  key: string;
  group: string;
  /** Gap of the group the tab would go to; null where a drop changes nothing. */
  index: number | null;
  /** The pointer is outside the window: a drop there opens a window. */
  out: boolean;
}

/** Distance from the end of the strip at which it starts to scroll, and its speed per frame. */
const EDGE_PX = 28;
const SCROLL_PX = 7;
/** Distance from the edge of the page, more than the title bar is high. */
const OUT_PX = 48;

/**
 * Dragging tabs with pointer events. A press only becomes a drag after a few
 * pixels, so clicks, double clicks, the tab menu and the buttons on a tab work
 * as before. Esc cancels. `onDrop` gets the keys the gap `index` refers to;
 * `onOut` is a drop outside the window, for tabs that `canLeave`.
 */
export function useTabDrag(onDrop: (key: string, group: string[], index: number) => void, canLeave: (key: string) => boolean, onOut: (key: string) => void) {
  const [drag, setDrag] = useState<TabDrag | null>(null);
  const drop = useRef({ onDrop, canLeave, onOut });
  drop.current = { onDrop, canLeave, onOut };
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);

  const onPointerDown = useCallback((e: React.PointerEvent<HTMLElement>, key: string, group: string, keys: string[]) => {
    // Touch scrolls the strip; the close and log buttons keep their press.
    if (e.button !== 0 || !e.isPrimary || e.pointerType === "touch" || (e.target as HTMLElement).closest("button")) return;
    stop.current?.();
    const tab = e.currentTarget;
    const strip = tab.closest<HTMLElement>("[role=tablist]");
    const mayLeave = drop.current.canLeave(key);
    if (!strip || (keys.length < 2 && !mayLeave)) return;
    const { pointerId, clientX: startX, clientY: startY } = e;
    let phase: "pressed" | "dragging" | "cancelled" = "pressed";
    let x = startX;
    let out = false;
    let frame = 0;
    let target: { keys: string[]; index: number } | null = null;

    const locate = () => {
      const shown = keys.flatMap((k) => {
        const el = strip.querySelector(`[data-tab-key="${k}"]`);
        return el ? [{ k, box: el.getBoundingClientRect() }] : [];
      });
      const at = shown.findIndex((item) => item.k === key);
      const index = dropIndex(
        shown.map((item) => item.box),
        x,
      );
      const moves = !out && at >= 0 && index !== at && index !== at + 1;
      target = moves ? { keys: shown.map((item) => item.k), index } : null;
      const next = moves ? index : null;
      setDrag((now) => (now?.key === key && now.index === next && now.out === out ? now : { key, group, index: next, out }));
    };
    const tick = () => {
      const { left, right } = strip.getBoundingClientRect();
      const by = out ? 0 : x < left + EDGE_PX ? -SCROLL_PX : x > right - EDGE_PX ? SCROLL_PX : 0;
      if (by !== 0) {
        const before = strip.scrollLeft;
        strip.scrollLeft += by;
        if (strip.scrollLeft !== before) locate();
      }
      frame = requestAnimationFrame(tick);
    };
    const end = () => {
      cancelAnimationFrame(frame);
      setDrag(null);
    };
    const cleanUp = () => {
      end();
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", cleanUp);
      window.removeEventListener("blur", cleanUp);
      window.removeEventListener("keydown", onKey, true);
      stop.current = null;
    };
    const onMove = (ev: PointerEvent) => {
      if (ev.pointerId !== pointerId || phase === "cancelled") return;
      // Released where the page could not see it.
      if ((ev.buttons & 1) === 0) return cleanUp();
      x = ev.clientX;
      out = mayLeave && (x < -OUT_PX || x > window.innerWidth + OUT_PX || ev.clientY < -OUT_PX || ev.clientY > window.innerHeight + OUT_PX);
      if (phase === "pressed") {
        if (!isDrag(x - startX, ev.clientY - startY)) return;
        phase = "dragging";
        // Only now: a captured press would send the clicks of the tab's buttons elsewhere.
        if (tab.isConnected) tab.setPointerCapture(pointerId);
        frame = requestAnimationFrame(tick);
      }
      locate();
    };
    const onUp = (ev: PointerEvent) => {
      if (ev.pointerId !== pointerId) return;
      const landed = phase === "dragging" ? target : null;
      const left = phase === "dragging" && out;
      if (phase !== "pressed") {
        // The release is no click on the tab.
        const swallow = (click: MouseEvent) => {
          click.preventDefault();
          click.stopPropagation();
        };
        window.addEventListener("click", swallow, { capture: true, once: true });
        window.setTimeout(() => window.removeEventListener("click", swallow, true));
      }
      cleanUp();
      if (left) drop.current.onOut(key);
      else if (landed) drop.current.onDrop(key, landed.keys, landed.index);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || phase !== "dragging") return;
      // Neither the terminal nor an open layer gets this one.
      ev.preventDefault();
      ev.stopPropagation();
      phase = "cancelled";
      end();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", cleanUp);
    window.addEventListener("blur", cleanUp);
    window.addEventListener("keydown", onKey, true);
    stop.current = cleanUp;
  }, []);

  return { drag, onPointerDown };
}
