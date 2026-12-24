import { useEffect, useMemo, useRef, useState } from "react";
import type { TreeNode } from "../api";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { looksLikeAddress, parseAddresses, type MonitorTarget } from "../monitor";
import { searchNodes } from "../search";

interface Choice {
  key: string;
  label: string;
  detail: string;
  targets: MonitorTarget[];
  /** Already in the list. */
  known: boolean;
}
const CHOICES = 8;

const NONE: ReadonlySet<string> = new Set();

interface Props {
  /** Saved hosts and folders. */
  nodes: TreeNode[];
  /** Those of them that can be picked. */
  targetsOf: (nodes: TreeNode[]) => MonitorTarget[];
  onPick: (targets: MonitorTarget[]) => void;
  /** Ids that are in the list already; without it one host is picked, not a list. */
  known?: ReadonlySet<string>;
  label: string;
  /** Text key of the entry for a typed `{address}`. */
  action: string;
  autoFocus?: boolean;
}

/** Search field for saved hosts that also takes any address. */
export default function HostPicker({ nodes, targetsOf, onPick, known, label: title, action, autoFocus }: Props) {
  const one = known === undefined;
  const watched = known ?? NONE;
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [index, setIndex] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const choices = useMemo((): Choice[] => {
    const typed = text.trim();
    const saved = targetsOf(searchNodes(nodes, typed).filter((node) => !node.isFolder)).slice(0, CHOICES).map((target): Choice => ({ key: target.id, label: target.name, detail: target.host, targets: [target], known: watched.has(target.id) }));
    const targets = parseAddresses(typed);
    if (targets.length === 0 || (one && targets.length > 1)) return saved;
    const label = t(action, { address: targets.length > 3 ? t("monitor.addresses", { n: targets.length }) : targets.map((target) => target.name).join(", ") });
    const other: Choice = { key: "typed", label, detail: t("monitor.not_saved"), targets, known: targets.every((target) => watched.has(target.id)) };
    // An address is meant as typed, unless a saved host has exactly this one.
    const own = saved.some((choice) => choice.detail.toLowerCase() === typed.toLowerCase());
    return looksLikeAddress(typed) && !own ? [other, ...saved] : [...saved, other];
  }, [text, nodes, targetsOf, watched, action, one]);
  const at = Math.min(index, Math.max(0, choices.length - 1));
  const showing = open && text.trim() !== "";
  useEscape(ESC.menu, () => setOpen(false), showing);
  useEffect(() => {
    list.current?.children[at]?.scrollIntoView({ block: "nearest" });
  }, [at, showing]);

  function add(choice: Choice | undefined) {
    if (!choice) return;
    if (!choice.known) onPick(choice.targets);
    setText("");
    setIndex(0);
  }
  return (
    <div className="relative" onBlur={() => setOpen(false)}>
      <input
        autoFocus={autoFocus}
        data-monitor-add={one ? undefined : true}
        data-trace-host={one ? true : undefined}
        role="combobox"
        aria-expanded={showing}
        aria-label={title}
        className="w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500"
        placeholder={title}
        spellCheck={false}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setIndex(0);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") setIndex(Math.min(at + 1, choices.length - 1));
          else if (e.key === "ArrowUp") setIndex(Math.max(at - 1, 0));
          else if (e.key === "Enter") add(choices[at]);
          else return;
          e.preventDefault();
        }}
      />
      {showing && (
        <div ref={list} role="listbox" className="absolute inset-x-0 top-full z-10 mt-1 max-h-72 overflow-y-auto rounded-md border border-slate-700 bg-slate-900 py-1 shadow-xl">
          {choices.length === 0 && <p className="px-3 py-1.5 text-slate-500">{t("monitor.add_none")}</p>}
          {choices.map((choice, i) => (
            <button
              key={choice.key}
              type="button"
              role="option"
              aria-selected={i === at}
              className={`flex w-full items-center gap-3 px-3 py-1.5 text-left ${i === at ? "bg-slate-800" : "hover:bg-slate-800/60"} ${choice.known ? "text-slate-500" : ""}`}
              // Keeps the focus in the field, for the next host.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => add(choice)}
            >
              <span className="min-w-0 truncate">{choice.label}</span>
              <span className="ml-auto max-w-[50%] shrink-0 truncate text-xs text-slate-500">{choice.known ? `\u2713 ${t("monitor.in_list")}` : choice.detail}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
