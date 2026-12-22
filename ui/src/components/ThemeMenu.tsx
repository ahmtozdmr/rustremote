import { useState } from "react";
import { t } from "../i18n";
import { SYSTEM_THEME, THEMES, selectedThemeId, swatches, themeName, type ThemeDef } from "../themes";

/** Lists longer than this get a filter box. */
const SEARCH_FROM = 12;

interface Props {
  /** Stored theme id. */
  value: string;
  onPick: (id: string) => void;
}

/** Theme picker for the palette button; stays open so themes can be compared. */
export default function ThemeMenu({ value, onPick }: Props) {
  const [query, setQuery] = useState("");
  const current = selectedThemeId(value);
  const q = query.trim().toLocaleLowerCase();
  const shown = THEMES.filter((d) => themeName(d).toLocaleLowerCase().includes(q));

  const row = (id: string, name: string, def?: ThemeDef) => (
    <button
      key={id}
      type="button"
      aria-pressed={id === current}
      className={`flex w-full items-center gap-2 px-3 py-1 text-left hover:bg-slate-800 ${id === current ? "text-sky-400" : ""}`}
      onClick={() => onPick(id)}
    >
      <span className="w-3 shrink-0 text-xs">{id === current ? "✓" : ""}</span>
      <span className="mr-auto truncate">{name}</span>
      {def && (
        <span
          aria-hidden="true"
          className="flex shrink-0 gap-0.5 rounded border border-slate-700 p-1"
          style={{ background: def.terminal.background }}
        >
          {swatches(def).map((color, i) => (
            <span key={i} className="h-2 w-2 rounded-full" style={{ background: color }} />
          ))}
        </span>
      )}
    </button>
  );

  return (
    <div className="w-60">
      {THEMES.length > SEARCH_FROM && (
        <div className="px-2 pb-1">
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("theme.search")}
            aria-label={t("theme.search")}
            className="w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none focus:border-sky-600"
          />
        </div>
      )}
      {!q && row(SYSTEM_THEME, t("theme.system"))}
      {(["dark", "light"] as const).map((mode) => {
        const defs = shown.filter((d) => d.mode === mode);
        return (
          defs.length > 0 && (
            <section key={mode}>
              <h3 className="px-3 pb-0.5 pt-2 text-[11px] uppercase tracking-wide text-slate-500">{t(`theme.group_${mode}`)}</h3>
              {defs.map((d) => row(d.id, themeName(d), d))}
            </section>
          )
        );
      })}
      {shown.length === 0 && <p className="px-3 py-2 text-xs text-slate-500">{t("theme.none")}</p>}
    </div>
  );
}
