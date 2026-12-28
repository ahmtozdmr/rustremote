import { useEffect, useState, useSyncExternalStore } from "react";
import { t } from "../i18n";
import { chooseCopy, copies, type Copy } from "../fileCopies";
import { etaSeconds, formatSize, percent, splitSeconds } from "../transferRate";
import { transferText } from "../transferText";
import { sftpQueue } from "../sftpQueue";

const TICK_MS = 500;

function shortEta(copy: Copy): string | null {
  const eta = etaSeconds(copy.rate.speed, copy.transferred, copy.total);
  if (eta === null) return null;
  const { h, m, s } = splitSeconds(eta);
  return h > 0 ? t("sftp.eta_h", { h, m }) : m > 0 ? t("sftp.eta_m", { m, s }) : t("sftp.eta_s", { s });
}

/** Pause or go on; only SFTP transfers can wait. */
function HoldButton({ copy }: { copy: Copy }) {
  if (copy.kind !== "sftp" || copy.stopping || copy.state === "lost") return null;
  const paused = copy.state === "paused";
  const id = Number(copy.id.split("/")[1]);
  return (
    <button type="button" className="order-last shrink-0 rounded px-1 leading-4 text-slate-400 hover:bg-slate-800 hover:text-slate-200" onClick={() => sftpQueue.hold([id], !paused)}>
      {t(paused ? "transfer.resume" : "transfer.pause")}
    </button>
  );
}

/** The name of one file, or how many there are. */
const what = (copy: Copy) => (copy.files && copy.files.total !== 1 && copy.kind === "rdp" ? t("copies.files", { n: copy.files.total }) : copy.label);

interface Props {
  tabTitle: (key: string) => string;
  onTab: (key: string) => void;
  /** Download files that wait on the server of a tab. */
  onFetch: (key: string) => void;
}

/** File copies of all tabs, in the middle of the status bar. */
export default function CopyStatus({ tabTitle, onTab, onFetch }: Props) {
  const list = useSyncExternalStore(copies.subscribe, copies.list);
  const busy = list.length > 0;
  // Also shows a copy once it takes a moment.
  const [, setTicks] = useState(0);
  useEffect(() => {
    if (!busy) return;
    const timer = window.setInterval(() => {
      copies.tick(Date.now());
      setTicks((n) => n + 1);
    }, TICK_MS);
    return () => window.clearInterval(timer);
  }, [busy]);
  const chosen = chooseCopy(list, Date.now());
  if (!chosen) return <span className="flex-1" />;
  const { copy, more } = chosen;
  const title = tabTitle(copy.tab);
  const size = copy.total === null ? "" : ` \u00b7 ${formatSize(copy.total)}`;
  const button = "flex min-w-0 items-center gap-1.5 rounded px-1.5 leading-4 tabular-nums hover:brightness-125";
  const close = (
    <button type="button" className="shrink-0 rounded px-1 leading-4 text-slate-500 hover:bg-slate-800 hover:text-slate-200" title={t("copies.hide")} aria-label={t("copies.hide")} onClick={() => copies.remove(copy.id)}>
      ×
    </button>
  );
  const pct = percent(copy.transferred, copy.total);
  return (
    <span data-copy-status={copy.state} role="status" className="flex min-w-0 flex-1 items-center justify-center gap-1">
      {(copy.state === "paused" || copy.state === "lost") && (
        <button
          type="button"
          className={`${button} bg-amber-900 text-amber-200`}
          title={[`${title}: ${copy.label}`, transferText(copy.transferred, copy.total, { ...copy.rate, speed: null }), t(copy.state === "lost" ? "copies.lost_hint" : "copies.open_tab")].join("\n")}
          onClick={() => onTab(copy.tab)}
        >
          <span className="truncate">{title}</span>
          <span className="shrink-0">
            {copy.stopping ? t("sftp.stopping") : [t(copy.state === "lost" ? "sftp.waits_connection" : "sftp.paused"), pct !== null && t("sftp.percent", { n: Math.floor(pct) })].filter(Boolean).join(" \u00b7 ")}
          </span>
          {more > 0 && <span className="shrink-0">+{more}</span>}
        </button>
      )}
      {(copy.state === "running" || copy.state === "paused") && <HoldButton copy={copy} />}
      {copy.state === "running" && (
        <button
          type="button"
          className={`${button} bg-sky-900/60 text-sky-200`}
          title={[`${title}: ${copy.label}`, transferText(copy.transferred, copy.total, copy.rate), t(copy.kind === "smb" ? "copies.open_window" : "copies.open_tab")].join("\n")}
          onClick={() => onTab(copy.tab)}
        >
          <span className="truncate">{[copy.arrow, title].filter(Boolean).join(" ")}</span>
          <span className="h-1 w-20 shrink-0 overflow-hidden rounded bg-slate-700">
            <span className="block h-1 rounded bg-sky-400" style={{ width: `${pct ?? 30}%` }} />
          </span>
          <span className="shrink-0">
            {copy.stopping ? t("sftp.stopping") : [pct === null ? formatSize(copy.transferred) : t("sftp.percent", { n: Math.floor(pct) }), shortEta(copy)].filter(Boolean).join(" \u00b7 ")}
          </span>
          {more > 0 && <span className="shrink-0 text-sky-300">+{more}</span>}
        </button>
      )}
      {copy.state === "offered" && (
        <>
          <span className="truncate text-slate-400" title={`${title}: ${copy.label}${size}\n${t("copies.offered_hint")}`}>
            {t("copies.offered", { what: what(copy), title })}
          </span>
          <button type="button" className={`${button} shrink-0 bg-slate-800 text-slate-200`} title={`${t("copies.fetch_hint")}${size}`} onClick={() => onFetch(copy.tab)}>
            {t("copies.fetch")}
          </button>
          {close}
        </>
      )}
      {copy.state === "ready" && (
        <>
          <button type="button" className={`${button} ${copy.partial ? "bg-amber-900 text-amber-200" : "bg-emerald-900 text-emerald-300"}`} title={t("copies.ready_hint", { title })} onClick={() => onTab(copy.tab)}>
            <span className="shrink-0">✓ {t(copy.partial ? "copies.ready_partial" : "copies.ready")}</span>
            <span className="truncate opacity-80">{what(copy)}</span>
          </button>
          {close}
        </>
      )}
      {(copy.state === "done" || copy.state === "failed") && (
        <>
          <button type="button" className={`${button} ${copy.state === "failed" ? "bg-red-900 text-red-300" : "bg-emerald-900/60 text-emerald-300"}`} title={t(copy.kind === "smb" ? "copies.open_window" : "copies.open_tab")} onClick={() => onTab(copy.tab)}>
            <span className="shrink-0">{copy.state === "failed" ? t("copies.failed") : `✓ ${t("copies.done")}`}</span>
            <span className="truncate opacity-80">{[title, copy.label].join(" \u00b7 ")}</span>
          </button>
          {close}
        </>
      )}
    </span>
  );
}
