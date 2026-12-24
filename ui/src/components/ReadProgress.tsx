import { useState } from "react";
import { errorText } from "../api";
import { groupOfRead, READ_GROUPS, type ReadGroup } from "../deviceRead";
import { clearReadRun, stopReadRun, type ReadRow, type ReadRun } from "../deviceReadStore";
import { t } from "../i18n";
import { danger, Frame, plain, primary } from "./BulkCommand";
import { Chip } from "./deviceParts";

const DOT: Record<ReadGroup | "running" | "waiting", string> = {
  failed: "bg-red-500",
  partly: "bg-amber-400",
  read: "bg-emerald-400",
  running: "animate-pulse bg-sky-400",
  waiting: "bg-slate-700",
};
const groupOf = (row: ReadRow) => (row.report ? groupOfRead(row.report) : row.state === "running" ? "running" : "waiting");

function stateText({ report, state }: ReadRow): string {
  if (!report) return t(state === "running" ? "run.state_running" : "run.state_waiting");
  switch (report.state) {
    case "read":
    case "partly":
    case "not_understood":
      return t(`read.state_${report.state}`, { n: report.answered, all: report.asked });
    case "too_long":
    case "not_stored":
      return t(`config.state_${report.state}`);
    default:
      return t(`run.state_${report.state}`);
  }
}

/** Why something is missing. */
function reason({ report }: ReadRow, inventory: boolean): string | null {
  if (!report) return null;
  if (report.error) return errorText(report.error);
  const ended = report.ended ?? report.state;
  if (ended === "question") return t("run.question", { text: report.answer ?? "" });
  if (ended === "no_prompt") return t("run.no_prompt");
  if (ended === "too_long") return t("read.too_long");
  if (report.ended) return t("read.ended", { why: t(`run.state_${report.ended}`) });
  if (report.state === "not_understood" || (report.state === "read" && report.understood === 0)) return t(inventory ? "read.nothing_inventory" : "read.nothing_check");
  return null;
}

/** A reading that is running or has just ended. */
export default function ReadProgress({ run, onClose, onShow, onAgain }: { run: ReadRun; onClose: () => void; onShow: () => void; onAgain: (ids: string[]) => void }) {
  const [filter, setFilter] = useState<ReadGroup | null>(null);
  const { rows, info } = run;
  const finished = rows.filter((r) => r.report).length;
  const count = (group: ReadGroup) => rows.filter((r) => groupOf(r) === group).length;
  const failed = rows.filter((r) => groupOf(r) === "failed");
  const rank = (row: ReadRow) => {
    const at = READ_GROUPS.indexOf(groupOf(row) as ReadGroup);
    return at < 0 ? READ_GROUPS.length : at;
  };
  const shown = rows.filter((r) => !filter || groupOf(r) === filter);
  // In the order of the list while it runs, what matters first when it is done.
  if (!run.running) shown.sort((a, b) => rank(a) - rank(b));
  const nothing = info.purpose === "before" && !info.check;
  return (
    <Frame
      title={run.running ? t("read.running_title", { done: finished, n: rows.length }) : t("read.done_title", { n: rows.length })}
      onClose={onClose}
      side={run.running && <button type="button" className={danger} disabled={run.stopping} onClick={stopReadRun}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>}
      footer={
        <>
          {!run.running && failed.length > 0 && <button type="button" className={plain} onClick={() => onAgain(failed.map((r) => r.id))}>{t("config.again", { n: failed.length })}</button>}
          <button type="button" className={plain} onClick={onClose}>{t(run.running ? "run.background" : "common.close")}</button>
          {!run.running && !nothing && (
            <button type="button" className={primary} onClick={() => { clearReadRun(); onShow(); }}>{t(`read.show_${info.purpose}`)}</button>
          )}
        </>
      }
    >
      <div className="h-1 shrink-0 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={finished} aria-valuemax={rows.length}>
        <div className="h-full bg-sky-500 transition-[width]" style={{ width: `${(100 * finished) / Math.max(1, rows.length)}%` }} />
      </div>
      {run.error && <p className="shrink-0 select-text text-red-400">{run.error}</p>}
      <div className="flex shrink-0 flex-wrap items-center gap-1.5">
        <Chip on={!filter} label={t("run.filter_all")} n={rows.length} onClick={() => setFilter(null)} />
        {READ_GROUPS.map((group) => (
          <Chip key={group} on={filter === group} label={t(`read.group_${group}`)} n={count(group)} dot={DOT[group]} onClick={() => setFilter(filter === group ? null : group)} />
        ))}
      </div>
      <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-read-results>
        {shown.map((row) => {
          const why = reason(row, info.purpose === "inventory");
          const { report } = row;
          return (
            <li key={row.id} className="border-b border-slate-800/60 px-3 py-1.5 [content-visibility:auto]">
              <div className="flex items-center gap-3">
                <span className="flex w-52 shrink-0 items-center gap-2">
                  <span className={`h-2 w-2 shrink-0 rounded-full ${DOT[groupOf(row)]}`} />
                  <span className="truncate" title={row.name}>{row.name}</span>
                </span>
                <span className="w-40 shrink-0 truncate font-mono text-slate-500">{row.host}</span>
                <span className="truncate">{stateText(row)}</span>
              </div>
              {why && <p className="mt-1 select-text whitespace-pre-wrap pl-4 text-amber-300">{why}</p>}
              {report?.answer && (report.ended ?? report.state) !== "question" && (
                <pre className="mt-1 select-text overflow-x-auto rounded border border-slate-800 bg-slate-950 p-2 font-mono text-[11px] text-slate-300">{report.answer}</pre>
              )}
            </li>
          );
        })}
        {shown.length === 0 && <li className="p-3 text-slate-500">{t("run.no_match")}</li>}
      </ul>
    </Frame>
  );
}
