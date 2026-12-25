import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { menuFor } from "../advanced";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { useAdvanced } from "../useAdvanced";
import { Swatch } from "./nodeFields";

export interface MenuItem {
  label: string;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  /** Left out in basic mode. */
  advanced?: boolean;
  /** Marks the current choice with a check. */
  checked?: boolean;
  /** Colour sample before the label; `null` = no colour. */
  swatch?: string | null;
  run: () => void;
  /** Opens to the side on hover or click; `run` is not used then. */
  submenu?: (MenuItem | "separator")[];
  /** Small x at the row's end; the menu stays open. */
  remove?: { label: string; run: () => void };
}

interface Props {
  x: number;
  y: number;
  /** `y` is the lower edge of the menu, for a button at the bottom of the window. */
  above?: boolean;
  items?: (MenuItem | "separator")[];
  /** Custom content instead of `items`. */
  children?: React.ReactNode;
  /** Muted last line (e.g. app name and version). */
  footer?: string;
  /** Button that opened the menu: its own click toggles, so it does not count as outside. */
  anchor?: HTMLElement;
  onClose: () => void;
}

const panel = "fixed z-40 max-h-[70vh] min-w-48 max-w-80 overflow-y-auto rounded-md border border-slate-700 bg-slate-900 py-1 text-sm shadow-xl";
/** Time to move the mouse over other rows on the way into a submenu. */
const SUBMENU_DELAY_MS = 200;

/** Submenu beside the row at `anchor`, on its left when there is no room on the right. */
function Submenu({ anchor, label, children }: { anchor: DOMRect; label: string; children: React.ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: anchor.right, top: anchor.top });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    const left = anchor.right + width + 4 <= window.innerWidth ? anchor.right : anchor.left - width;
    setPos({
      left: Math.max(4, left),
      // The first entry on the level of its row (padding and border above it).
      top: Math.max(4, Math.min(anchor.top - 5, window.innerHeight - height - 4)),
    });
  }, [anchor]);
  return (
    <div ref={ref} role="menu" aria-label={label} data-over-native className={panel} style={pos}>
      {children}
    </div>
  );
}

function Rows({ items, onClose }: { items: (MenuItem | "separator")[]; onClose: () => void }) {
  const [open, setOpen] = useState<{ at: number; anchor: DOMRect } | null>(null);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  function show(at: number, row: HTMLElement) {
    window.clearTimeout(timer.current);
    if (open?.at !== at) setOpen({ at, anchor: row.getBoundingClientRect() });
  }
  function hover(at: number, item: MenuItem, row: HTMLElement) {
    window.clearTimeout(timer.current);
    if (open?.at === at) return;
    if (item.submenu && !item.disabled) {
      timer.current = window.setTimeout(() => show(at, row), open ? SUBMENU_DELAY_MS : 0);
    } else if (open) {
      timer.current = window.setTimeout(() => setOpen(null), SUBMENU_DELAY_MS);
    }
  }

  return items.map((item, i) =>
    item === "separator" ? (
      <div key={`sep-${i}`} className="my-1 border-t border-slate-800" />
    ) : (
      <div
        key={`${i}-${item.label}`}
        className={`flex items-center hover:bg-slate-800 ${open?.at === i ? "bg-slate-800" : ""}`}
        onMouseEnter={(e) => hover(i, item, e.currentTarget)}
      >
        <button
          role="menuitem"
          disabled={item.disabled}
          aria-haspopup={item.submenu ? "menu" : undefined}
          aria-expanded={item.submenu ? open?.at === i : undefined}
          className={`flex min-w-0 flex-1 items-center px-3 py-1.5 text-left hover:bg-slate-800 disabled:opacity-40 disabled:hover:bg-transparent ${
            item.danger ? "text-red-400" : ""
          }`}
          onClick={(e) => {
            if (item.submenu) {
              show(i, e.currentTarget.parentElement ?? e.currentTarget);
              return;
            }
            onClose();
            item.run();
          }}
        >
          {item.swatch !== undefined && (
            <span className="mr-2 flex">
              <Swatch color={item.swatch} />
            </span>
          )}
          <span className="mr-auto truncate">{item.label}</span>
          {item.checked && <span className="ml-3 text-sky-400">✓</span>}
          {item.hint && <kbd className="ml-4 min-w-0 truncate text-xs text-slate-500">{item.hint}</kbd>}
          {item.submenu && <span className="ml-4 text-xs text-slate-500">▸</span>}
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
        {item.submenu && open?.at === i && (
          <Submenu anchor={open.anchor} label={item.label}>
            <Rows items={item.submenu} onClose={onClose} />
          </Submenu>
        )}
      </div>
    ),
  );
}

/** Small floating menu, clamped to the viewport; closes on outside click, Escape, blur or scroll. */
export default function ContextMenu({ x, y, above = false, items = [], children, footer, anchor, onClose }: Props) {
  useLayer(ESC.menu, onClose);
  const advanced = useAdvanced();
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      left: Math.max(4, Math.min(x, window.innerWidth - width - 4)),
      top: Math.max(4, Math.min(above ? y - height : y, window.innerHeight - height - 4)),
    });
  }, [x, y, above]);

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
      data-over-native
      className={panel}
      style={pos}
      onContextMenu={(e) => e.preventDefault()}
    >
      {children}
      <Rows items={menuFor(items, advanced)} onClose={onClose} />
      {footer && <p className="mt-1 border-t border-slate-800 px-3 pb-0.5 pt-1.5 text-[11px] text-slate-500">{footer}</p>}
    </div>
  );
}
