import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";

export interface MenuItem {
  label: string;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  /** Marks the current choice with a check. */
  checked?: boolean;
  run: () => void;
  /** Small x at the row's end; the menu stays open. */
  remove?: { label: string; run: () => void };
}

interface Props {
  x: number;
  y: number;
  items?: (MenuItem | "separator")[];
  /** Custom content instead of `items`. */
  children?: React.ReactNode;
  /** Muted last line (e.g. app name and version). */
  footer?: string;
  /** Button that opened the menu: its own click toggles, so it does not count as outside. */
  anchor?: HTMLElement;
  onClose: () => void;
}

/** Small floating menu, clamped to the viewport; closes on outside click, Escape, blur or scroll. */
export default function ContextMenu({ x, y, items = [], children, footer, anchor, onClose }: Props) {
  useLayer(ESC.menu, onClose);
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      left: Math.max(4, Math.min(x, window.innerWidth - width - 4)),
      top: Math.max(4, Math.min(y, window.innerHeight - height - 4)),
    });
  }, [x, y]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node) && !anchor?.contains(e.target as Node)) onClose();
    };
    const onWheel = (e: WheelEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("blur", onClose);
    window.addEventListener("wheel", onWheel, { passive: true });
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("blur", onClose);
      window.removeEventListener("wheel", onWheel);
    };
  }, [onClose, anchor]);

  return (
    <div
      ref={ref}
      role={children ? "dialog" : "menu"}
      className="fixed z-40 max-h-[70vh] min-w-48 max-w-80 overflow-y-auto rounded-md border border-slate-700 bg-slate-900 py-1 text-sm shadow-xl"
      style={pos}
      onContextMenu={(e) => e.preventDefault()}
    >
      {children}
      {items.map((item, i) =>
        item === "separator" ? (
          <div key={`sep-${i}`} className="my-1 border-t border-slate-800" />
        ) : (
          <div key={`${i}-${item.label}`} className="flex items-center hover:bg-slate-800">
          <button
            role="menuitem"
            disabled={item.disabled}
            className={`flex min-w-0 flex-1 items-center px-3 py-1.5 text-left hover:bg-slate-800 disabled:opacity-40 disabled:hover:bg-transparent ${
              item.danger ? "text-red-400" : ""
            }`}
            onClick={() => {
              onClose();
              item.run();
            }}
          >
            <span className="mr-auto truncate">{item.label}</span>
            {item.checked && <span className="ml-3 text-sky-400">✓</span>}
            {item.hint && <kbd className="ml-4 text-xs text-slate-500">{item.hint}</kbd>}
          </button>
          {item.remove && (
            <button
              type="button"
              className="mr-1.5 h-6 w-6 shrink-0 rounded text-slate-500 hover:bg-slate-700 hover:text-red-400"
              title={item.remove.label}
              aria-label={item.remove.label}
              onClick={(e) => {
                e.stopPropagation();
                item.remove?.run();
              }}
            >
              ×
            </button>
          )}
          </div>
        ),
      )}
      {footer && <p className="mt-1 border-t border-slate-800 px-3 pb-0.5 pt-1.5 text-[11px] text-slate-500">{footer}</p>}
    </div>
  );
}
