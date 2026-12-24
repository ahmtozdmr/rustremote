import { useState } from "react";
import type { DeviceAnswer } from "../api";
import { isOld } from "../deviceRead";
import { getLang, t } from "../i18n";
import CopyButton from "./CopyButton";

/** Small parts that the windows for switches and firewalls share. */
export const chip = "rounded-full border px-2 py-0.5 text-xs";
export const chipOn = "border-sky-500 bg-sky-900/60 text-sky-200";
export const small = "shrink-0 whitespace-nowrap rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800 disabled:opacity-40";
export const box = "min-h-0 flex-1 select-text overflow-auto rounded-lg border border-slate-800 bg-slate-950 font-mono text-[11px] leading-[1.5]";

/** Unix seconds as date and time. */
export const when = (secs: number) => new Date(secs * 1000).toLocaleString(getLang(), { dateStyle: "medium", timeStyle: "short" });

/** How old an answer from the backups is; marked when much can have changed since. */
export function AsOf({ secs }: { secs: number }) {
  const old = isOld(secs);
  return (
    <span className={`shrink-0 ${old ? "text-amber-400" : "text-slate-500"}`} title={old ? t("lookup.old_hint") : undefined}>
      {t("lookup.as_of", { when: when(secs) })}
    </span>
  );
}

export function Chip({ on, label, n, dot, onClick }: { on: boolean; label: string; n: number; dot?: string; onClick: () => void }) {
  return (
    <button type="button" aria-pressed={on} className={`${chip} ${on ? chipOn : "border-slate-700"} ${n === 0 ? "opacity-50" : ""}`} onClick={onClick}>
      {dot && <span className={`mr-1.5 inline-block h-2 w-2 rounded-full ${dot}`} />}
      {label} {n}
    </button>
  );
}

/** Lines added and removed. */
export function Counts({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="shrink-0 tabular-nums">
      <span className="text-emerald-400">+{added}</span> <span className="text-red-400">−{removed}</span>
    </span>
  );
}

/** What a device wrote, command by command, as it came. */
export function RawOutput({ answers }: { answers: DeviceAnswer[] }) {
  const [command, setCommand] = useState(0);
  const current = answers[command] ?? answers[0];
  if (!current) return <p className="flex-1 text-slate-500">{t("run.no_output")}</p>;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <div className="flex flex-wrap items-center gap-1.5">
        {answers.map(([name], n) => (
          <button key={name} type="button" aria-pressed={name === current[0]} className={`${chip} font-mono ${name === current[0] ? chipOn : "border-slate-700"}`} onClick={() => setCommand(n)}>
            {name}
          </button>
        ))}
        {current[1] && <CopyButton text={current[1]} />}
      </div>
      <pre className={`${box} p-3 text-slate-200`} data-raw-output>{current[1] || t("run.no_output")}</pre>
    </div>
  );
}
