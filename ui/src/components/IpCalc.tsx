import { useState } from "react";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { calcNetwork, calcRows, splitNetwork } from "../ipCalc";
import Movable from "./Movable";
import CopyButton from "./CopyButton";

const input = "rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";
/** Smaller networks listed at once. */
const MAX_LIST = 256;

/** IP calculator; used in the Tools panel and in a dialog. */
export function IpCalcForm({ start = "", autoFocus }: { start?: string; autoFocus?: boolean }) {
  const [text, setText] = useState(start);
  const [split, setSplit] = useState("");
  const net = calcNetwork(text);
  const parts = net && split ? splitNetwork(net, Number(split), MAX_LIST) : null;
  return (
    <div className="space-y-2">
      <input
        className={`${input} w-full`}
        aria-label={t("calc.input")}
        placeholder="10.20.4.0/22"
        value={text}
        autoFocus={autoFocus}
        spellCheck={false}
        onChange={(e) => setText(e.target.value)}
      />
      {!net && <p className={`text-xs ${text.trim() ? "text-amber-400" : "text-slate-500"}`}>{t("calc.hint")}</p>}
      {net && (
        <dl className="select-text rounded-md border border-slate-800 bg-slate-950 p-2 text-[13px]">
          {calcRows(net).map(({ key, value }) => (
            <div key={key} className="flex items-start gap-2">
              <dt className="w-20 shrink-0 pt-0.5 text-xs text-slate-500">{t(`calc.${key}`)}</dt>
              <dd className="min-w-0 flex-1 break-words font-mono">{value}</dd>
              <CopyButton text={value} />
            </div>
          ))}
        </dl>
      )}
      {net && net.prefix < net.bits && (
        <label className="flex items-center gap-2 text-xs text-slate-400">
          {t("calc.split")}
          <select className={`${input} py-1`} value={split} onChange={(e) => setSplit(e.target.value)}>
            <option value="">-</option>
            {Array.from({ length: Math.min(net.bits - net.prefix, 32) }, (_, i) => net.prefix + i + 1).map((prefix) => (
              <option key={prefix} value={prefix}>
                /{prefix}
              </option>
            ))}
          </select>
          {parts && <span className="tabular-nums">{t("calc.count", { n: String(parts.total) })}</span>}
          {parts && (
            <span className="ml-auto">
              <CopyButton text={parts.networks.join("\n")} />
            </span>
          )}
        </label>
      )}
      {parts && (
        <ul className="max-h-40 select-text overflow-y-auto rounded-md border border-slate-800 bg-slate-950 p-2 font-mono text-xs">
          {parts.networks.map((n) => (
            <li key={n}>{n}</li>
          ))}
          {parts.total > BigInt(parts.networks.length) && <li className="font-sans text-slate-500">{t("calc.first", { n: MAX_LIST })}</li>}
        </ul>
      )}
    </div>
  );
}

export default function IpCalcDialog({ start, onClose }: { start: string; onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable role="dialog" aria-label={t("calc.title")} onMouseDown={(e) => e.stopPropagation()} className="w-[26rem] rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="mb-3 flex items-center gap-2">
          <h2 className="min-w-0 flex-1 truncate font-semibold">{t("calc.title")}</h2>
          <button type="button" className="rounded px-1.5 text-slate-400 hover:bg-slate-800" title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        </div>
        <IpCalcForm start={start} autoFocus />
      </Movable>
    </div>
  );
}
