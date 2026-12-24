import { useState } from "react";
import type { NetAnswer } from "../api";
import { t } from "../i18n";
import type { DeviceRead } from "../netTables";
import CopyButton from "./CopyButton";

const STATE_COLOR: Record<NetAnswer["state"], string> = { read: "text-slate-400", refused: "text-amber-400", cut: "text-red-400" };

/** What a device wrote on each command: rows, refusals and every line that was not understood. */
export default function NetAnswers({ read }: { read: DeviceRead }) {
  const [open, setOpen] = useState<string | null>(null);
  const answers = read.report.tables?.answers ?? [];
  return (
    <ul className="space-y-1 text-xs" data-net-answers>
      {answers.map((answer) => (
        <li key={answer.command} className="rounded border border-slate-800">
          <button
            type="button"
            aria-expanded={open === answer.command}
            className="flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-slate-800/60"
            onClick={() => setOpen(open === answer.command ? null : answer.command)}
          >
            <code className="min-w-0 flex-1 truncate text-slate-300" title={answer.command}>{answer.command}</code>
            <span className={`shrink-0 ${STATE_COLOR[answer.state]}`}>{t(`ports.answer_${answer.state}`, { n: answer.rows })}</span>
            {answer.unreadTotal > 0 && <span className="shrink-0 text-amber-400">{t("ports.unread", { n: answer.unreadTotal })}</span>}
          </button>
          {answer.unreadTotal > 0 && (
            <div className="border-t border-slate-800 px-2 py-1">
              <p className="text-slate-500">{t("ports.unread_hint")}</p>
              <pre className="mt-1 max-h-40 select-text overflow-auto font-mono text-[11px] text-amber-200" data-net-unread>{answer.unread.join("\n")}</pre>
              {answer.unread.length < answer.unreadTotal && <p className="text-slate-500">{t("ports.unread_more", { n: answer.unreadTotal - answer.unread.length })}</p>}
            </div>
          )}
          {open === answer.command && (
            <div className="border-t border-slate-800 px-2 py-1">
              <p className="flex items-center text-slate-500">
                <span className="mr-auto">{t("ports.raw")}</span>
                <CopyButton text={`### ${answer.command}\n${answer.raw}\n`} />
              </p>
              <pre className="max-h-60 select-text overflow-auto font-mono text-[11px] text-slate-300">{answer.raw || "—"}</pre>
            </div>
          )}
        </li>
      ))}
    </ul>
  );
}
