import { useEffect, useMemo, useRef, useState } from "react";
import type { TreeNode } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { FOUND_ROW, FOUND_TEXT } from "../colors";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { NodeIcon } from "../icons";
import { PointerPick } from "../pointerPick";
import { matchParts, shortNote } from "../search";
import { t, useLang } from "../i18n";
import { canCheck, type HostState } from "../hostCheck";
import { StatusDot } from "./TreeView";

/** Rows drawn at most; typing more is faster than scrolling further. */
export const MAX_ROWS = 50;

interface Props {
  query: string;
  matches: TreeNode[];
  nodesById: Map<string, TreeNode>;
  hostStatus: Record<string, HostState>;
  onQuery: (query: string) => void;
  /** Show the host or folder in the tree. */
  onPick: (node: TreeNode) => void;
  /** The result list opened or closed. */
  onShowing?: (showing: boolean) => void;
}

/** A text of a result with the typed part marked. */
function Found({ text, query }: { text: string; query: string }) {
  return matchParts(text, query).map((part, i) => (part.hit ? <mark key={i} className={FOUND_TEXT}>{part.text}</mark> : part.text));
}

/** Quick search between the tree and the properties: results open above the box, the tree stays as it is. */
export default function HostSearch({ query, matches, nodesById, hostStatus, onQuery, onPick, onShowing }: Props) {
  useLang();
  const box = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [index, setIndex] = useState(0);
  const [pointer] = useState(() => new PointerPick());
  const rows = useMemo(() => matches.slice(0, MAX_ROWS), [matches]);
  const at = Math.min(index, Math.max(0, rows.length - 1));
  const showing = open && query.trim() !== "";
  useEffect(() => {
    onShowing?.(showing);
    return () => onShowing?.(false);
  }, [showing, onShowing]);

  useEffect(() => {
    list.current?.children[at]?.scrollIntoView({ block: "nearest" });
  }, [at, showing]);
  useEffect(() => {
    if (!showing) return;
    const onDown = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    // A click into a web or RDP tab reaches this page only as a lost focus.
    const onBlur = () => setOpen(false);
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [showing]);

  useEscape(ESC.menu, () => setOpen(false), showing);
  useEscape(ESC.search, () => {
    const focused = document.activeElement === input.current;
    if (!focused && !query) return false;
    onQuery("");
    input.current?.blur();
  });

  function pick(node: TreeNode | undefined) {
    if (!node) return;
    setOpen(false);
    onQuery("");
    input.current?.blur();
    onPick(node);
  }

  return (
    <div ref={box} className="relative shrink-0 border-t border-slate-800 p-1.5">
      {showing && (
        <div
          ref={list}
          role="listbox"
          onMouseEnter={(e) => pointer.enter(e)}
          className="absolute inset-x-1 bottom-full z-20 mb-1 max-h-72 overflow-y-auto rounded-md border border-slate-700 bg-slate-900 py-1 text-slate-200 shadow-xl"
        >
          {rows.length === 0 && <p className="px-3 py-2 text-[13px] text-slate-500">{t("filter.none")}</p>}
          {rows.map((node, i) => {
            const folder = node.parent ? nodesById.get(node.parent)?.name : undefined;
            const tags = (node.isFolder ? node.ownTags : node.tags).map((tag) => `#${tag}`).join("  ");
            return (
              <div
                key={node.id}
                role="option"
                aria-selected={i === at}
                onMouseMove={(e) => pointer.moved(e) && setIndex(i)}
                onClick={() => pick(node)}
                className={`cursor-pointer px-2.5 py-1 ${i === at ? FOUND_ROW : ""}`}
              >
                <div className="flex items-center gap-2 text-[13px]">
                  <span className="flex w-3.5 shrink-0 justify-center">
                    {node.isFolder ? <NodeIcon icon={node.icon} protocol={node.protocol} isFolder size={13} className="text-amber-400" /> : canCheck(node) && <StatusDot inline state={hostStatus[node.id]} />}
                  </span>
                  <span className="truncate"><Found text={node.name} query={query} /></span>
                  {node.host && <span className="ml-auto max-w-[55%] shrink-0 truncate pl-2 text-[11px] text-slate-500"><Found text={node.host} query={query} /></span>}
                </div>
                {node.description && <p className="truncate pl-[22px] text-[11px] leading-4 text-slate-400"><Found text={shortNote(node.description)} query={query} /></p>}
                {(folder || tags) && (
                  <p className="truncate pl-[22px] text-[11px] leading-4 text-slate-500">
                    {folder}
                    {folder && tags && "  "}
                    <Found text={tags} query={query} />
                  </p>
                )}
              </div>
            );
          })}
        </div>
      )}
      {/* A field like those of the forms, with a stronger border: it must stand out between the tree and the properties. */}
      <label className="flex h-8 cursor-text items-center gap-2 rounded-md border border-slate-500 bg-slate-950 px-2 focus-within:border-sky-400">
        <span className="flex shrink-0 text-sky-400">
          <ChromeIcon name="search" size={15} />
        </span>
        <input
          ref={input}
          role="combobox"
          aria-expanded={showing}
          className="min-w-0 flex-1 bg-transparent text-[13px] text-slate-200 outline-none placeholder:text-slate-400"
          placeholder={t("filter.placeholder")}
          aria-label={t("filter.placeholder")}
          spellCheck={false}
          value={query}
          onFocus={() => setOpen(true)}
          onChange={(e) => {
            onQuery(e.target.value);
            setIndex(0);
            setOpen(true);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") pick(rows[at]);
            else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setOpen(true);
              setIndex(Math.max(0, Math.min(rows.length - 1, at + (e.key === "ArrowDown" ? 1 : -1))));
            }
          }}
        />
        {query && (
          <button
            type="button"
            className="rounded px-1 leading-none text-slate-400 hover:bg-slate-800 hover:text-slate-200"
            title={t("filter.clear")}
            aria-label={t("filter.clear")}
            onClick={() => {
              onQuery("");
              input.current?.focus();
            }}
          >
            ×
          </button>
        )}
      </label>
    </div>
  );
}
