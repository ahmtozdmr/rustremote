import { t, useLang } from "../i18n";
import { LOOKS, type Look } from "../looks";
import { selectedThemeId, swatches, SYSTEM_THEME, themeName, THEMES } from "../themes";

/** A small drawing of a look, in the colours of the theme in use. */
function Miniature({ look: { fresh, glow, cabin } }: { look: Look }) {
  const mark = (i: number) => (i < 3 ? "#8b5cf6" : "#f97316");
  const tone = (n: number) => `var(--color-slate-${n})`;
  const tabWidth = cabin ? 84 : 107;
  return (
    <svg viewBox="0 0 150 90" className="block w-full rounded-md bg-slate-950" aria-hidden="true">
      {cabin && [12, 26, 40].map((y) => <rect key={y} x="4" y={y} width="9" height="8" rx="2" fill={tone(700)} />)}
      <g transform={cabin ? "translate(17 3)" : undefined}>
        <rect width="42" height={cabin ? 78 : 82} rx={cabin ? 4 : 0} fill={tone(900)} />
        {[14, 24, 34, 44, 54, 64].map((y, i) => {
          const host = i % 3 !== 0;
          return (
            <g key={y}>
              {!fresh && <rect y={y - 3} width="2.5" height="10" fill={mark(i)} />}
              {fresh && host && <rect x="8" y={y - 3} width="1.2" height="10" fill={mark(i)} />}
              <rect x={host ? 13 : 6} y={y} width={host ? 14 : 18} height="3" rx="1.5" fill={tone(host ? 500 : 300)} />
              {host && <circle cx={fresh ? 37 : 11} cy={y + (fresh ? 1.5 : 3)} r="1.6" fill={i === 4 ? "#ef4444" : "#10b981"} />}
            </g>
          );
        })}
      </g>
      <g transform={cabin ? "translate(62 3)" : "translate(43 0)"}>
        <rect width={tabWidth} height="12" rx={cabin ? 3 : 0} fill={tone(900)} />
        {fresh ? (
          <>
            {glow && <rect className="miniature-glow" x="4" y="7" width="26" height="6" rx="3" fill="var(--color-sky-400)" />}
            <rect x="4" y={glow ? 9.5 : 0} width="26" height="1.8" rx="0.9" fill="var(--color-sky-400)" />
            <rect x="36" y={glow ? 9.8 : 0} width="24" height="1.2" fill="#f97316" opacity="0.6" />
            <rect x="8" y="4" width="17" height="3" rx="1.5" fill={tone(300)} />
            <rect x="40" y="4" width="15" height="3" rx="1.5" fill={tone(500)} />
          </>
        ) : (
          <>
            <rect x="4" y="2" width="32" height="8" rx="3" fill="#8b5cf6" opacity="0.35" />
            <rect x="16" y="3" width="18" height="6" rx="2" fill={tone(950)} />
            <rect x="39" y="2" width="32" height="8" rx="3" fill="#f97316" opacity="0.35" />
          </>
        )}
        {[46, 60, 38, 52].map((width, i) => (
          <rect key={width} x="4" y={20 + i * 7} width={width} height="2.6" rx="1.3" fill={i ? tone(600) : "#84cc16"} />
        ))}
      </g>
      <rect y="83" width="150" height="7" fill={cabin ? "none" : tone(900)} />
      <rect x="4" y="85.3" width="22" height="2.4" rx="1.2" fill={tone(500)} />
      <rect x="29" y="85.3" width="9" height="2.4" rx="1.2" fill="#10b981" />
    </svg>
  );
}

interface Props {
  /** Id of the look in use. */
  look: string;
  onLook: (id: string) => void;
  /** Stored theme id. */
  theme: string;
  onTheme: (id: string) => void;
}

/** Settings > Theme and look: two choices that do not touch each other. */
export default function LookPicker({ look, onLook, theme, onTheme }: Props) {
  useLang();
  const current = selectedThemeId(theme);
  const focus = "has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-sky-400";
  const colours = (id: string, name: string, dots: string[] | null, background?: string) => (
    <label
      key={id}
      className={`flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 ${focus} ${id === current ? "ring-2 ring-sky-500" : "ring-1 ring-slate-800 hover:ring-slate-600"}`}
    >
      <input type="radio" name="theme" className="sr-only" checked={id === current} onChange={() => onTheme(id)} />
      <span
        className={`flex h-6 w-9 shrink-0 items-center justify-center gap-0.5 rounded border border-slate-700 ${dots ? "" : "bg-linear-120 from-slate-950 from-50% to-slate-300 to-50%"}`}
        style={{ background }}
        aria-hidden="true"
      >
        {dots?.map((color, i) => <span key={i} className="h-1.5 w-1.5 rounded-full" style={{ background: color }} />)}
      </span>
      <span className="truncate text-[13px]">{name}</span>
    </label>
  );
  return (
    <>
      <fieldset data-looks>
        <legend className="font-semibold">{t("look.title")}</legend>
        <p className="mb-3 text-xs text-slate-500">{t("look.hint")}</p>
        <div className="grid grid-cols-3 gap-x-3 gap-y-4">
          {LOOKS.map((entry) => {
            const on = entry.id === look;
            return (
              <label key={entry.id} className="cursor-pointer">
                <input type="radio" name="look" value={entry.id} className="peer sr-only" checked={on} onChange={() => onLook(entry.id)} />
                <span className={`block rounded-lg p-[3px] ring-2 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-4 peer-focus-visible:outline-sky-400 ${on ? "ring-sky-500" : "ring-slate-800 hover:ring-slate-600"}`}>
                  <Miniature look={entry} />
                </span>
                <span className={`mt-1.5 block ${on ? "font-semibold text-slate-100" : ""}`}>{t(`look.${entry.id}`)}</span>
                <span className="block text-xs text-slate-500">{t(`look.${entry.id}.hint`)}</span>
              </label>
            );
          })}
        </div>
      </fieldset>
      <fieldset className="mt-6" data-themes>
        <legend className="font-semibold">{t("look.colors")}</legend>
        <p className="mb-3 text-xs text-slate-500">{t("look.colors.hint")}</p>
        <div className="grid grid-cols-3 gap-2 p-0.5">
          {colours(SYSTEM_THEME, t("theme.system"), null)}
          {THEMES.map((def) => {
            const [text, , green, , blue] = swatches(def);
            return colours(def.id, themeName(def), [text!, green!, blue!], def.terminal.background);
          })}
        </div>
      </fieldset>
    </>
  );
}
