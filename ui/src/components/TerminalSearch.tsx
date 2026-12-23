import { useEffect, useRef, useState } from "react";
import type { Terminal } from "@xterm/xterm";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { TerminalFind, type FindState } from "../terminalFind";
import type { SearchOptions } from "../terminalSearch";

interface Props {
  term: Terminal;
  /** A new object starts again with this text (empty = the last one). */
  start: { query: string };
  /** The tab is in front. */
  active: boolean;
  onClose: () => void;
}

/** Last search, for all tabs while the app runs. */
let last: { query: string; options: SearchOptions } = { query: "", options: { caseSensitive: false, regex: false } };

/** Search bar at the top right of a terminal. */
export default function TerminalSearch({ term, start, active, onClose }: Props) {
  const [query, setQuery] = useState(start.query || last.query);
  const [options, setOptions] = useState(last.options);
  const [state, setState] = useState<FindState | null>(null);
  const find = useRef<TerminalFind | null>(null);
  const field = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const own = new TerminalFind(term, setState);
    find.current = own;
    return () => {
      find.current = null;
      own.dispose();
    };
  }, [term]);
  useEffect(() => {
    if (start.query) setQuery(start.query);
    field.current?.focus();
    field.current?.select();
  }, [start]);
  useEffect(() => {
    last = { query, options };
    find.current?.search(query, options);
  }, [term, query, options]);
  // With the terminal focused, Esc belongs to the server.
  useEscape(ESC.search, onClose, active);

  const toggle = (name: keyof SearchOptions, text: string, label: string) => (
    <button
      type="button"
      title={label}
      aria-label={label}
      aria-pressed={options[name]}
      className={`shrink-0 rounded px-1 py-0.5 font-mono text-xs ${options[name] ? "bg-sky-700 text-white" : "text-slate-400 hover:bg-slate-700"}`}
      onClick={() => {
        setOptions((o) => ({ ...o, [name]: !o[name] }));
        field.current?.focus();
      }}
    >
      {text}
    </button>
  );
  const move = (up: boolean, text: string, label: string) => (
    <button
      type="button"
      title={label}
      aria-label={label}
      disabled={!state?.count}
      className="shrink-0 rounded px-1 text-slate-400 hover:bg-slate-700 hover:text-slate-200 disabled:pointer-events-none disabled:opacity-40"
      onClick={() => find.current?.step(up)}
    >
      {text}
    </button>
  );
  const result = !query || !state ? "" : state.invalid ? t("find.invalid") : state.count === 0 ? t("find.none") : t("find.count", { current: state.current, count: state.more ? `${state.count}+` : state.count });
  return (
    <div role="search" className="absolute right-4 top-1 z-10 flex items-center gap-1 rounded-md border border-slate-700 bg-slate-900 p-1 text-sm shadow-lg">
      <input
        ref={field}
        className={`w-52 rounded border bg-slate-950 px-2 py-0.5 text-xs outline-none ${state?.invalid ? "border-red-500" : "border-slate-700 focus:border-sky-500"}`}
        placeholder={t("find.placeholder")}
        aria-label={t("find.placeholder")}
        spellCheck={false}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter") return;
          e.preventDefault();
          find.current?.step(!e.shiftKey);
        }}
      />
      {toggle("caseSensitive", "Aa", t("find.case"))}
      {toggle("regex", ".*", t("find.regex"))}
      <span role="status" className="min-w-14 text-center text-xs tabular-nums text-slate-400">
        {result}
      </span>
      {move(true, "↑", t("find.up"))}
      {move(false, "↓", t("find.down"))}
      <button type="button" title={t("find.close")} aria-label={t("find.close")} className="shrink-0 rounded px-1 text-slate-400 hover:bg-slate-700 hover:text-slate-200" onClick={onClose}>
        ×
      </button>
    </div>
  );
}
