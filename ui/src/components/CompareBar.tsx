import type { Comparison } from "../folderCompare";
import { t } from "../i18n";

interface Props {
  comparison: Comparison;
  /** Names of the two sides. */
  left: string;
  right: string;
  onlyDifferent: boolean;
  onOnlyDifferent: (on: boolean) => void;
  /** Files compared by content so far; null while nothing is compared. */
  reading: { done: number; total: number } | null;
  onContent: () => void;
  onSelect: (side: "left" | "right") => void;
  error: string | null;
}

/** What the comparison of the two folders has found. */
export default function CompareBar({ comparison: { counts, open }, left, right, onlyDifferent, onOnlyDifferent, reading, onContent, onSelect, error }: Props) {
  const button = "rounded border border-slate-700 px-1.5 py-0.5 hover:bg-slate-800 disabled:opacity-40";
  const equal = counts.left + counts.right + counts.different + counts.date === 0;
  return (
    <div data-compare className="shrink-0 border-t border-slate-800 px-2 py-1.5 text-xs">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        {equal ? (
          <span role="status" className="text-emerald-400">{t("compare.equal")}</span>
        ) : (
          <span role="status" className="flex flex-wrap gap-x-3 tabular-nums">
            <span className="text-emerald-400">{t("compare.only_in", { name: left, n: counts.left })}</span>
            <span className="text-emerald-400">{t("compare.only_in", { name: right, n: counts.right })}</span>
            <span className="text-amber-400">{t("compare.different", { n: counts.different })}</span>
            {counts.date > 0 && <span className="text-sky-400" title={t("compare.date_hint")}>{t("compare.date", { n: counts.date })}</span>}
            <span className="text-slate-400">{t("compare.same", { n: counts.same })}</span>
          </span>
        )}
        <label className="flex items-center gap-1">
          <input type="checkbox" className="accent-sky-500" checked={onlyDifferent} onChange={(e) => onOnlyDifferent(e.target.checked)} />
          {t("compare.only_different")}
        </label>
        <span className="ml-auto flex flex-wrap gap-1.5">
          <button type="button" className={button} title={t("compare.select_hint")} disabled={counts.left + counts.different === 0} onClick={() => onSelect("left")}>{t("compare.select_left")}</button>
          <button type="button" className={button} title={t("compare.select_hint")} disabled={counts.right + counts.different === 0} onClick={() => onSelect("right")}>{t("compare.select_right")}</button>
          {(open.length > 0 || reading) && (
            <button type="button" className={button} title={t("compare.content_hint")} onClick={onContent}>
              {reading ? `${t("compare.reading", reading)} ×` : t("compare.content", { n: open.length })}
            </button>
          )}
        </span>
      </div>
      {error && <p role="alert" className="mt-1 select-text break-words text-red-400">{error}</p>}
      <p className="mt-1 text-slate-500">{t("compare.note")}</p>
    </div>
  );
}
