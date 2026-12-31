import { useEffect, useRef, useState } from "react";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";

export interface Choice<T> {
  key: string;
  label: string;
  detail: string;
  /** Already in the list. */
  known: boolean;
  value: T;
}

/** Search field that puts what is chosen into a list. */
export default function AddHost<T>({ name, label, autoFocus, none, noteFor, button, choicesFor, onAdd }: {
  /** The field gets `data-<name>`. */
  name: string;
  label: string;
  autoFocus?: boolean;
  /** Said when nothing fits. */
  none: string;
  /** Said below the choices, and in place of `none`. */
  noteFor?: (typed: string) => string | null;
  /** Text of a button that does the same as Enter. */
  button?: string;
  choicesFor: (typed: string) => Choice<T>[];
  onAdd: (value: T) => void;
}) {
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [index, setIndex] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const typed = text.trim();
  const showing = open && typed !== "";
  const choices = showing ? choicesFor(typed) : [];
  const note = showing ? noteFor?.(typed) : null;
  const at = Math.min(index, Math.max(0, choices.length - 1));
  useEscape(ESC.menu, () => setOpen(false), showing);
  useEffect(() => {
    list.current?.children[at]?.scrollIntoView({ block: "nearest" });
  }, [at, showing]);

  function add(choice: Choice<T> | undefined) {
    if (!choice) return;
    if (!choice.known) onAdd(choice.value);
    setText("");
    setIndex(0);
  }
  return (
    <div className="relative flex shrink-0 gap-2" onBlur={() => setOpen(false)}>
      <input
        ref={field}
        autoFocus={autoFocus}
        {...{ [`data-${name}`]: true }}
        role="combobox"
        aria-expanded={showing}
        aria-label={label}
        className="min-w-0 flex-1 rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500"
        placeholder={label}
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
      {button && (
        <button
          type="button"
          {...{ [`data-${name}-button`]: true }}
          className="shrink-0 rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
          disabled={typed === ""}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            // After the list was closed the first click shows what would be added.
            if (showing) add(choices[at]);
            field.current?.focus();
            setOpen(true);
          }}
        >
          {button}
        </button>
      )}
      {showing && (
        <div ref={list} role="listbox" className="absolute inset-x-0 top-full z-10 mt-1 max-h-72 overflow-y-auto rounded-md border border-slate-700 bg-slate-900 py-1 shadow-xl">
          {choices.length === 0 && !note && <p className="px-3 py-1.5 text-slate-500">{none}</p>}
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
          {note && <p role="status" className="px-3 py-1.5 text-amber-400" data-add-note>{note}</p>}
        </div>
      )}
    </div>
  );
}
