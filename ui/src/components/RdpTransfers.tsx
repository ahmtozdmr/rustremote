import { useCallback, useEffect, useRef, useState } from "react";
import { displayApi, type RdpFilesGone, type RdpFileTransfer, type RdpTransferDirection } from "../api";
import { copies, type CopyInfo } from "../fileCopies";
import { t } from "../i18n";
import { idleRate, percent, startRate, updateRate, type Rate } from "../transferRate";
import { transfers } from "../transfers";
import { transferText } from "../transferText";

/** Copies that are over sooner than this are not shown at all. */
const SHOW_AFTER_MS = 400;
/** How long the result stays. */
const RESULT_MS = 3000;
/** A download still has to be pasted: long enough to read that. */
const PASTE_HINT_MS = 15000;

interface Item extends RdpFileTransfer {
  rate: Rate;
  startedAt: number;
  endedAt: number | null;
  stopping: boolean;
}

interface Running {
  stop: AbortController;
  end: () => void;
}

const running = (item: Item) => item.state === "started" || item.state === "progress";

/** Sessions with files that wait on their server, by tab. */
const waiting = new Map<string, string>();

/** Download the files that wait on the server of a tab. */
export async function fetchCopied(tabKey: string): Promise<void> {
  const sessionId = waiting.get(tabKey);
  if (sessionId) await displayApi.fetchFiles(sessionId);
}

/** Tell the status bar, which shows copies of all tabs. */
function report(tab: string, event: RdpFileTransfer, now: number) {
  const id = `${tab}/${event.direction}`;
  const down = event.direction === "remoteToLocal";
  const info: CopyInfo = {
    tab,
    kind: "rdp",
    label: event.fileName,
    arrow: down ? "\u2193" : "\u2191",
    files: { done: event.fileIndex, total: event.fileCount },
    transferred: event.bytesTransferred,
    total: event.totalBytes,
  };
  if (event.state === "offered") {
    waiting.set(tab, event.sessionId);
    copies.offer(id, info, now);
  } else if (event.state === "started") copies.start(id, info, now);
  else if (event.state === "progress") copies.progress(id, info, now);
  else if (event.state === "cancelled") {
    copies.remove(id);
    // Still on the server's clipboard.
    if (down && waiting.has(tab)) copies.offer(id, { ...info, transferred: 0 }, now);
  } else {
    copies.progress(id, info, now);
    copies.end(id, down && event.pasteable ? "ready" : event.state === "failed" || down ? "failed" : "done", now, event.state === "failed");
  }
}

/** File copies over the RDP clipboard of one tab: at most one in each direction. */
export function useRdpTransfers(tabKey: string) {
  const [items, setItems] = useState<Item[]>([]);
  const live = useRef(new Map<RdpTransferDirection, Running>());

  const onTransfer = useCallback(
    (event: RdpFileTransfer | RdpFilesGone) => {
      const now = Date.now();
      if (event.state === "gone") {
        waiting.delete(tabKey);
        copies.gone(tabKey);
        return;
      }
      report(tabKey, event, now);
      if (event.state === "offered") return;
      const { direction, sessionId } = event;
      const active = event.state === "started" || event.state === "progress";
      if (active && !live.current.has(direction)) {
        // Known to the whole app, so closing the tab asks first.
        const stop = new AbortController();
        // Files copied on another server are read through its tab, so that one counts too.
        const owners = direction === "localToRemote" ? [...new Set([tabKey, ...waiting.keys()])] : tabKey;
        void transfers.run(owners, "rdp", stop, (signal) => {
          signal.addEventListener("abort", () => {
            copies.stopping(`${tabKey}/${direction}`);
            setItems((prev) => prev.map((item) => (item.direction === direction ? { ...item, stopping: true } : item)));
            void displayApi.cancelTransfer(sessionId, direction).catch(() => undefined);
          });
          return new Promise<void>((resolve) => live.current.set(direction, { stop, end: resolve }));
        });
      }
      setItems((prev) => {
        const others = prev.filter((item) => item.direction !== direction);
        const old = prev.find((item) => item.direction === direction && running(item));
        const base = event.state === "started" || !old ? { rate: { ...startRate(now), bytes: event.bytesTransferred }, startedAt: now, stopping: false } : old;
        // Too quick to have been shown: no result either.
        if (event.state === "cancelled" && now - base.startedAt < SHOW_AFTER_MS) return others;
        if (event.state === "done" && (event.direction === "localToRemote" || event.pasteable) && now - base.startedAt < SHOW_AFTER_MS) return others;
        return [...others, { ...event, startedAt: base.startedAt, endedAt: active ? null : now, stopping: base.stopping, rate: updateRate(base.rate, event.bytesTransferred, now) }];
      });
      if (!active) {
        live.current.get(direction)?.end();
        live.current.delete(direction);
        // Not a later copy's result.
        const over = (item: Item) => item.direction === direction && !running(item) && item.endedAt === now;
        const stays = direction === "remoteToLocal" && event.state !== "cancelled" ? PASTE_HINT_MS : RESULT_MS;
        window.setTimeout(() => setItems((prev) => prev.filter((item) => !over(item))), stays);
      }
    },
    [tabKey],
  );

  /** The session is gone and its copies with it. */
  const reset = useCallback(() => {
    for (const { end } of live.current.values()) end();
    live.current.clear();
    waiting.delete(tabKey);
    copies.drop(tabKey, "rdp");
    setItems([]);
  }, [tabKey]);
  useEffect(() => reset, [reset]);

  // Shows a copy once it takes a moment, and forgets the speed of a stalled one.
  const anyRunning = items.some(running);
  useEffect(() => {
    if (!anyRunning) return;
    const timer = window.setInterval(() => {
      const now = Date.now();
      setItems((prev) => prev.map((item) => (running(item) ? { ...item, rate: idleRate(item.rate, now) } : item)));
    }, SHOW_AFTER_MS);
    return () => window.clearInterval(timer);
  }, [anyRunning]);

  const cancel = useCallback((direction: RdpTransferDirection) => live.current.get(direction)?.stop.abort(), []);
  return { items, onTransfer, reset, cancel };
}

/** Slim bar at the top edge of the remote desktop; the rest stays usable. */
export default function RdpTransferBar({ items, onCancel }: { items: Item[]; onCancel: (direction: RdpTransferDirection) => void }) {
  const now = Date.now();
  const shown = items.filter((item) => !running(item) || now - item.startedAt >= SHOW_AFTER_MS);
  if (shown.length === 0) return null;
  return (
    <div className="pointer-events-none absolute inset-x-0 top-0 z-10 flex flex-col items-center gap-px">
      {shown.map((item) => {
        const active = running(item);
        const failed = item.state === "failed";
        const pct = percent(item.bytesTransferred, item.totalBytes);
        const down = item.direction === "remoteToLocal";
        const lost = item.state === "done" && down && !item.pasteable;
        const hint = !down || item.state === "cancelled" ? null : active ? "rdpcopy.wait" : item.pasteable ? "rdpcopy.ready" : lost ? "rdpcopy.lost" : null;
        return (
          <div key={item.direction} role="status" className="pointer-events-auto w-[34rem] max-w-full rounded-b-md border border-t-0 border-slate-700 bg-slate-900/95 px-3 pb-1.5 pt-1 text-xs shadow-lg">
            <div className="flex items-center gap-2">
              <span className="text-teal-400" title={t(down ? "rdpcopy.down" : "rdpcopy.up")}>
                {down ? "↓" : "↑"}
              </span>
              <span className="min-w-0 truncate text-slate-200">{item.fileName}</span>
              {item.fileCount > 1 && <span className="shrink-0 tabular-nums text-slate-500">{`${item.fileIndex}/${item.fileCount}`}</span>}
              <span className={`ml-auto shrink-0 tabular-nums ${failed ? "text-red-400" : "text-slate-400"}`}>
                {active
                  ? item.stopping
                    ? t("sftp.stopping")
                    : transferText(item.bytesTransferred, item.totalBytes, item.rate)
                  : t(failed ? "rdpcopy.failed" : item.state === "cancelled" ? "sftp.cancelled" : "sftp.done")}
              </span>
              {active && (
                <button
                  type="button"
                  className="shrink-0 rounded px-1 text-slate-500 hover:bg-slate-700 hover:text-red-400 disabled:opacity-40"
                  title={t("transfer.stop")}
                  aria-label={t("transfer.stop")}
                  disabled={item.stopping}
                  onClick={() => onCancel(item.direction)}
                >
                  ×
                </button>
              )}
            </div>
            {hint && !item.stopping && <div className={lost ? "text-red-400" : active ? "text-slate-500" : "text-teal-300"}>{t(hint)}</div>}
            <div className="mt-1 h-0.5 rounded bg-slate-800">
              <div
                className={`h-0.5 rounded ${failed ? "bg-red-500" : item.state === "cancelled" ? "bg-slate-600" : "bg-teal-500"}`}
                style={{ width: `${item.state === "done" ? 100 : (pct ?? 30)}%` }}
              />
            </div>
          </div>
        );
      })}
    </div>
  );
}
