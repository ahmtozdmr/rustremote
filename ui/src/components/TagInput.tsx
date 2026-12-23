import { useEffect, useRef, useState } from "react";
import { t } from "../i18n";
import { fold } from "../search";
import { draftTags, hasTag, type TagDraft } from "../tags";

/** Known tags offered below the box. */
const OFFERED = 12;

export function TagChip({ tag, onRemove, title }: { tag: string; onRemove?: () => void; title?: string }) {
  return (
    <span
      title={title}
      className={`inline-flex max-w-full items-center gap-1 rounded-full px-2 py-0.5 text-[11px] leading-4 ${onRemove ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-400"}`}
    >
      <span className="truncate">{tag}</span>
      {onRemove && (
        <button type="button" className="hover:text-red-400" title={t("tags.remove", { tag })} aria-label={t("tags.remove", { tag })} onClick={onRemove}>
          ×
        </button>
      )}
    </span>
  );
}

/** Tags as chips with a box for more; Enter or a comma finishes one. */
export default function TagInput({ value, onChange, known, inherited = [], autoFocus }: {
  value: TagDraft;
  onChange: (value: TagDraft) => void;
  /** Tags in use, offered as buttons. */
  known: string[];
  /** Tags from folders above; shown, not editable. */
  inherited?: string[];
  autoFocus?: boolean;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [focused, setFocused] = useState(false);
  // Closed after the click, not when the focus goes: the offers going away between
  // press and release would move what was clicked from under the mouse.
  useEffect(() => {
    if (!focused) return;
    let timer = 0;
    const check = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => !box.current?.contains(document.activeElement) && setFocused(false), 50);
    };
    window.addEventListener("pointerup", check, true);
    window.addEventListener("keyup", check, true);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pointerup", check, true);
      window.removeEventListener("keyup", check, true);
    };
  }, [focused]);
  const typed = fold(value.text.trim().replace(/^#/, ""));
  const taken = [...value.tags, ...inherited];
  const offers = focused ? known.filter((tag) => !hasTag(taken, tag) && fold(tag).includes(typed)).slice(0, OFFERED) : [];
  const finish = () => onChange({ tags: draftTags(value), text: "" });
  return (
    <div ref={box} className="space-y-1.5" onFocus={() => setFocused(true)}>
      <div className="flex flex-wrap items-center gap-1 rounded-md border border-slate-700 bg-slate-950 px-1.5 py-1 focus-within:border-sky-500">
        {inherited.map((tag) => (
          <TagChip key={`up-${tag}`} tag={tag} title={t("tags.from_folder")} />
        ))}
        {value.tags.map((tag) => (
          <TagChip key={tag} tag={tag} onRemove={() => onChange({ ...value, tags: value.tags.filter((other) => other !== tag) })} />
        ))}
        <input
          className="min-w-20 flex-1 bg-transparent px-1 py-0.5 outline-none"
          aria-label={t("tags.label")}
          placeholder={taken.length === 0 ? t("tags.placeholder") : ""}
          spellCheck={false}
          autoFocus={autoFocus}
          value={value.text}
          onChange={(e) => {
            const next = { ...value, text: e.target.value };
            onChange(/[,;|]/.test(next.text) ? { tags: draftTags(next), text: "" } : next);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && value.text.trim()) {
              e.preventDefault();
              finish();
            } else if (e.key === "Backspace" && !value.text && value.tags.length > 0) {
              onChange({ tags: value.tags.slice(0, -1), text: "" });
            }
          }}
        />
      </div>
      {offers.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {offers.map((tag) => (
            <button
              key={tag}
              type="button"
              className="max-w-full truncate rounded-full border border-slate-700 px-2 py-0.5 text-[11px] leading-4 text-slate-300 hover:border-sky-500"
              // Keeps the focus in the box.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onChange({ tags: [...value.tags, tag], text: "" })}
            >
              + {tag}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
