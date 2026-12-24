import { useCallback, useEffect, useRef, type FormHTMLAttributes, type PointerEvent, type Ref } from "react";
import { keepInView, keepReachable, type Offset } from "../windowPlace";

interface Props extends FormHTMLAttributes<HTMLElement> {
  as?: "div" | "form";
  ref?: Ref<HTMLElement>;
}

/** Pressing one of these is not a pull at the window. */
const CONTROLS = "button, input, select, textarea, a, label, summary, [role=button], [draggable=true], .select-text";
/** Upper edge that always works, also when the title is scrolled away. */
const EDGE = 20;

/**
 * The box of a window over the page. It can be moved by its upper part, down to
 * the end of its title: the element with `data-title`, else the first heading.
 * Its parent is the area it stays in, for most windows the dark backdrop.
 */
export default function Movable({ as = "div", ref, className = "", onMouseDown, children, ...rest }: Props) {
  const Box = as as "div";
  const box = useRef<HTMLElement>(null);
  /** Where the user put the window. */
  const wanted = useRef<Offset>({ x: 0, y: 0 });
  /** Where it is: the same, unless there is no room. */
  const current = useRef<Offset>({ x: 0, y: 0 });
  /** Whether the user left it partly outside; else it is kept in view as a whole. */
  const outside = useRef(false);
  /** Pointer minus offset while the title is held. */
  const grip = useRef<Offset | null>(null);

  const place = useCallback((at: Offset, keep: typeof keepInView) => {
    const el = box.current;
    const area = el?.parentElement?.getBoundingClientRect();
    if (!el || !area?.width || !area.height) return;
    const { x, y } = current.current;
    const { left, top, width, height } = el.getBoundingClientRect();
    const next = keep(at, { left: left - x - area.left, top: top - y - area.top, width, height }, area);
    current.current = next;
    // Not `translate` or `transform`: a window or menu opened inside would then be placed from this box, not from the page.
    el.style.left = `${next.x}px`;
    el.style.top = `${next.y}px`;
  }, []);

  // Results make the window grow, and the app window may get smaller.
  useEffect(() => {
    const el = box.current;
    if (!el?.parentElement) return;
    const observer = new ResizeObserver(() => {
      if (!grip.current) place(wanted.current, outside.current ? keepReachable : keepInView);
    });
    observer.observe(el);
    observer.observe(el.parentElement);
    return () => observer.disconnect();
  }, [place, as]);

  /** Whether the pointer is on the part that moves the window. */
  function onTitle(e: PointerEvent<HTMLElement>) {
    const el = e.currentTarget;
    const target = e.target as HTMLElement;
    // A window opened from this one passes its events on.
    if (target.closest("[data-movable]") !== el || target.closest(CONTROLS)) return false;
    const top = el.getBoundingClientRect().top;
    const title = el.querySelector("[data-title]") ?? el.querySelector("h2");
    if (e.clientY < top || e.clientY > Math.max(top + EDGE, title?.getBoundingClientRect().bottom ?? 0)) return false;
    const { left, width } = target.getBoundingClientRect();
    const scrollbar = target.offsetWidth - target.clientWidth;
    return scrollbar < 5 || e.clientX < left + width - scrollbar;
  }

  function drop() {
    if (!grip.current) return;
    grip.current = null;
    wanted.current = current.current;
    const el = box.current?.getBoundingClientRect();
    const area = box.current?.parentElement?.getBoundingClientRect();
    if (el && area) outside.current = el.left < area.left - 1 || el.right > area.right + 1 || el.bottom > area.bottom + 1;
  }

  return (
    <Box
      {...rest}
      data-movable
      ref={(el) => {
        box.current = el;
        if (typeof ref === "function") ref(el);
        else if (ref) ref.current = el;
      }}
      className={`relative ${className}`}
      onPointerDown={(e) => {
        if (e.button !== 0 || !e.isPrimary || !onTitle(e)) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        grip.current = { x: e.clientX - current.current.x, y: e.clientY - current.current.y };
      }}
      onMouseDown={(e) => {
        // Else the pull selects text such as a shown password, and the next pull drags that text. Also keeps the keyboard in its field.
        if (grip.current) e.preventDefault();
        onMouseDown?.(e);
      }}
      onPointerMove={(e) => {
        if (grip.current) place({ x: e.clientX - grip.current.x, y: e.clientY - grip.current.y }, keepReachable);
        else e.currentTarget.style.cursor = onTitle(e) ? "move" : "";
      }}
      onPointerUp={drop}
      onLostPointerCapture={drop}
    >
      {children}
    </Box>
  );
}
