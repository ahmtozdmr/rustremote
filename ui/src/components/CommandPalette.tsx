import { useEffect, useMemo, useRef, useState } from "react";
import { PICKED_ROW } from "../colors";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { PointerPick } from "../pointerPick";
import { paletteScore } from "../search";
import type { HostState } from "../hostCheck";
import { StatusDot } from "./TreeView";

export interface PaletteItem {
  id: string;
  label: string;
  hint?: string;
  /** Hosts only: searched but never shown, it may hold something private. */
  description?: string | null;
  /** Hosts only: tree node whose online state is shown next to the address. */
  nodeId?: string;
  group: string;
  /** Hidden in basic mode: found by typing, not listed before. */
  advanced?: boolean;
  /** Not offered in the menus either: found by typing, not listed before. */
  typedOnly?: boolean;
  run: () => void;
  /** Show the item in the connection tree (hosts only). */
  reveal?: () => void;
}

interface Props {
  items: PaletteItem[];
  /** Rows made from the text itself, shown first. */
  typed: (query: string) => PaletteItem[];
  hostStatus: Record<string, HostState>;
  onClose: () => void;
}

export default function CommandPalette({ items, typed, hostStatus, onClose }: Props) {
  useLayer(ESC.dialog, onClose);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const [pointer] = useState(() => new PointerPick());

  const results = useMemo(() => {
    const found = items
      .filter((item) => !(item.advanced || item.typedOnly) || query.trim() !== "")
      .map((item) => ({ item, s: paletteScore(query, `${item.label} ${item.hint ?? ""} ${item.group}`, item.description) }))
      .filter((r): r is { item: PaletteItem; s: number } => r.s !== null)
      .sort((a, b) => a.s - b.s)
      .slice(0, 50)
      .map((r) => r.item);
    return [...typed(query), ...found];
  }, [items, typed, query]);

  useEffect(() => setIndex(0), [query]);
  useEffect(() => {
    listRef.current?.children[index]?.scrollIntoView({ block: "nearest" });
  }, [index]);

  function choose(item: PaletteItem | undefined, revealOnly = false) {
    if (!item) return;
    onClose();
    if (!revealOnly) item.run();
    item.reveal?.();
  }

  // A click into a web or RDP tab beside the palette reaches this page only as a lost focus.
  useEffect(() => {
    window.addEventListener("blur", onClose);
    return () => window.removeEventListener("blur", onClose);
  }, [onClose]);

  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/50 pt-20" onClick={onClose}>
      <div data-over-native className="w-[36rem] overflow-hidden rounded-xl border border-slate-700 bg-slate-900 shadow-2xl" onClick={(e) => e.stopPropagation()}>
        <input
          autoFocus
          className="w-full border-b border-slate-800 bg-transparent px-4 py-3 outline-none"
          placeholder={t("palette.placeholder")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setIndex((i) => Math.min(results.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setIndex((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter") {
              e.preventDefault();
              choose(results[index], e.shiftKey);
            }
          }}
        />
        <div ref={listRef} onMouseEnter={(e) => pointer.enter(e)} className="max-h-96 overflow-y-auto py-1 text-sm">
          {results.map((item, i) => (
            <div
              key={item.id}
              onMouseMove={(e) => pointer.moved(e) && setIndex(i)}
              onClick={() => choose(item)}
              className={`flex cursor-pointer items-center gap-3 px-4 py-1.5 ${i === index ? PICKED_ROW : ""}`}
            >
              <span className="w-20 shrink-0 text-xs text-slate-500">{item.group}</span>
              <span className="min-w-0 truncate">{item.label}</span>
              {item.hint && (
                <span className="ml-auto flex min-w-0 items-center gap-1.5 pl-3 text-xs text-slate-500">
                  {item.nodeId && <StatusDot inline state={hostStatus[item.nodeId]} />}
                  <span className="truncate">{item.hint}</span>
                </span>
              )}
              {item.advanced && <span className="ml-auto shrink-0 pl-3 text-xs text-slate-500">{t("mode.advanced")}</span>}
              {item.reveal && (
                <button
                  className={`shrink-0 rounded px-1 text-xs text-slate-400 hover:bg-slate-700 hover:text-sky-300 ${item.hint ? "" : "ml-auto"}`}
                  title={t("palette.reveal")}
                  onClick={(e) => {
                    e.stopPropagation();
                    choose(item, true);
                  }}
                >
                  ⌖
                </button>
              )}
            </div>
          ))}
          {results.length === 0 && <p className="px-4 py-3 text-slate-500">{t("palette.no_results")}</p>}
        </div>
      </div>
    </div>
  );
}
