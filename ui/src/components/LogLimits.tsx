import { useEffect, useState } from "react";
import { api, type AppSettings } from "../api";
import { t } from "../i18n";
import type { LogUsage } from "../sessionLogs";
import { formatSize } from "../transferRate";
import { input, Row } from "./settingsForm";

type Limits = Pick<AppSettings["logging"], "max_file_mb" | "max_file_lines" | "max_total_mb" | "keep_days">;

interface Props {
  /** Not saved yet. */
  settings: AppSettings;
  onChange: (limits: Partial<Limits>) => void;
}

const TYPING_MS = 400;

/** Largest values, as `normalized` in app_settings.rs keeps them. */
const FIELDS: { key: keyof Limits; unit: "mb" | "lines" | "days"; max: number; step: number }[] = [
  { key: "max_file_mb", unit: "mb", max: 1024, step: 1 },
  { key: "max_file_lines", unit: "lines", max: 10_000_000, step: 1000 },
  { key: "max_total_mb", unit: "mb", max: 1_000_000, step: 100 },
  { key: "keep_days", unit: "days", max: 3650, step: 1 },
];

/** How big the logs that start by themselves get, and which of them are deleted. */
export default function LogLimits({ settings, onChange }: Props) {
  const [usage, setUsage] = useState<LogUsage | null>(null);
  const { dir, max_file_mb, max_total_mb, keep_days } = settings.logging;

  useEffect(() => {
    let stale = false;
    const timer = window.setTimeout(() => {
      api
        .sessionLogUsage(settings)
        .then((now) => !stale && setUsage(now))
        .catch(() => !stale && setUsage(null));
    }, TYPING_MS);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
    // The other settings make no difference.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dir, max_file_mb, max_total_mb, keep_days]);

  return (
    <fieldset className="mt-3 border-t border-slate-800 pt-3" data-log-limits>
      <legend className="sr-only">{t("settings.log.limits")}</legend>
      <p className="font-semibold">{t("settings.log.limits")}</p>
      <p className="mt-1 text-xs leading-relaxed text-slate-400">{t("settings.log.limits.text")}</p>
      {FIELDS.map(({ key, unit, max, step }) => (
        <Row key={key} label={t(`settings.log.${key}`)} hint={t(`settings.log.${key}.hint`)}>
          <input
            type="number"
            min={0}
            max={max}
            step={step}
            className={`${input} w-32`}
            value={settings.logging[key]}
            onChange={(e) => onChange({ [key]: Math.min(max, Math.max(0, Math.trunc(Number(e.target.value)))) })}
          />
          <span className="text-slate-500">{t(`settings.log.unit.${unit}`)}</span>
        </Row>
      ))}
      <p className="mt-1 text-xs leading-relaxed text-slate-400">{t("settings.log.deleted")}</p>
      {usage && (
        <p role="status" className="mt-2 text-xs text-slate-300">
          {t("settings.log.usage", { n: usage.files, size: formatSize(usage.bytes) })}{" "}
          <span className={usage.oldFiles > 0 ? "text-amber-400" : undefined}>
            {usage.oldFiles > 0 ? t("settings.log.usage.old", { n: usage.oldFiles, size: formatSize(usage.oldBytes) }) : t("settings.log.usage.none")}
          </span>
        </p>
      )}
    </fieldset>
  );
}
