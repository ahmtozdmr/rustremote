import type { TransferProgress } from "../api";
import { t } from "../i18n";
import { formatSize, percent, type Rate } from "../transferRate";
import { transferText } from "../transferText";

/** `files` is known for several files only. */
export type Progress = TransferProgress & { files?: { done: number; total: number } };

export interface Transfer {
  id: number;
  label: string;
  progress: Progress;
  rate: Rate;
  done: boolean;
  /** Stops the transfer. */
  stop: AbortController;
  stopping?: boolean;
  cancelled?: boolean;
  /** Files that were there already and stay as they are. */
  skipped?: number;
  /** Links to folders that were not followed. */
  links?: number;
  error?: string;
}

/** Until the size is known and nothing has arrived there is nothing to count. */
function progressText({ progress: { transferred, total, files }, rate }: Transfer): string {
  if (total === null && transferred === 0) return t("sftp.preparing");
  const text = transferText(transferred, total, rate);
  return files ? `${t("sftp.file_count", files)} \u00b7 ${text}` : text;
}

function resultText(item: Transfer): string {
  if (item.error) return t("sftp.failed");
  if (item.cancelled) return t("sftp.cancelled");
  const parts = [formatSize(item.progress.transferred), t("sftp.done")];
  if (item.skipped) parts.push(t("sftp.skipped", { n: item.skipped }));
  if (item.links) parts.push(t("sftp.links_skipped", { n: item.links }));
  return parts.join(" \u00b7 ");
}

/** Running and finished transfers of the panel. */
export default function TransferList({ transfers, onDismiss }: { transfers: readonly Transfer[]; onDismiss: (id: number) => void }) {
  if (transfers.length === 0) return null;
  const button = "ml-2 shrink-0 rounded px-1 text-slate-500 hover:bg-slate-700 disabled:opacity-40";
  return (
    <div data-transfers className="max-h-[40%] shrink-0 space-y-1 overflow-y-auto border-t border-slate-800 p-2">
      {transfers.map((item) => {
        const pct = percent(item.progress.transferred, item.progress.total);
        return (
          <div key={item.id} data-transfer className="text-xs">
            <div className="flex">
              <span className="mr-auto truncate">{item.label}</span>
              {item.done && <span className={`ml-2 shrink-0 ${item.error ? "text-red-400" : "text-slate-400"}`}>{resultText(item)}</span>}
              {item.error && (
                <button type="button" className={`${button} hover:text-slate-200`} title={t("common.close")} aria-label={t("common.close")} onClick={() => onDismiss(item.id)}>
                  ×
                </button>
              )}
              {!item.done && (
                <button type="button" className={`${button} hover:text-red-400`} title={t("transfer.stop")} aria-label={t("transfer.stop")} disabled={item.stopping} onClick={() => item.stop.abort()}>
                  ×
                </button>
              )}
            </div>
            {!item.done && <p className="truncate tabular-nums text-slate-400">{item.stopping ? t("sftp.stopping") : progressText(item)}</p>}
            <div className="mt-0.5 h-1 rounded bg-slate-800">
              <div
                className={`h-1 rounded ${item.error ? "bg-red-500" : item.cancelled ? "bg-slate-600" : "bg-teal-500"}`}
                style={{ width: `${item.done && !item.cancelled ? 100 : (pct ?? (item.progress.transferred > 0 ? 30 : 0))}%` }}
              />
            </div>
            {item.error && <p className="select-text whitespace-pre-wrap break-words text-red-400">{item.error}</p>}
          </div>
        );
      })}
    </div>
  );
}
