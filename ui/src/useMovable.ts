import { useCallback, useEffect, useRef, useState } from "react";
import { keepInView, type Offset } from "./windowPlace";

/**
 * Lets a small window be moved by its title. `box` and `style` go on the window,
 * `title` on the title bar; buttons in it keep their clicks.
 */
export function useMovable() {
  const box = useRef<HTMLDivElement>(null);
  const [offset, setOffset] = useState<Offset>({ x: 0, y: 0 });
  const current = useRef(offset);
  /** Pointer minus offset while the title is held. */
  const grip = useRef<Offset | null>(null);

  const place = useCallback((wanted: Offset) => {
    const el = box.current;
    if (!el) return;
    const { x, y } = current.current;
    const { left, top, width, height } = el.getBoundingClientRect();
    const next = keepInView(wanted, { left: left - x, top: top - y, width, height }, { width: window.innerWidth, height: window.innerHeight });
    if (next.x === x && next.y === y) return;
    current.current = next;
    // At once, so that the next measurement fits the offset.
    el.style.translate = `${next.x}px ${next.y}px`;
    setOffset(next);
  }, []);

  // Results make the window grow, and the app window may get smaller.
  useEffect(() => {
    const fit = () => place(current.current);
    const observer = new ResizeObserver(fit);
    if (box.current) observer.observe(box.current);
    window.addEventListener("resize", fit);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", fit);
    };
  }, [place]);

  const drop = () => {
    grip.current = null;
  };
  return {
    box,
    style: { translate: `${offset.x}px ${offset.y}px` },
    title: {
      onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
        if (e.button !== 0 || !e.isPrimary || (e.target as HTMLElement).closest("button")) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        grip.current = { x: e.clientX - current.current.x, y: e.clientY - current.current.y };
      },
      onPointerMove: (e: React.PointerEvent<HTMLElement>) => {
        if (grip.current) place({ x: e.clientX - grip.current.x, y: e.clientY - grip.current.y });
      },
      onPointerUp: drop,
      onLostPointerCapture: drop,
    },
  };
}
