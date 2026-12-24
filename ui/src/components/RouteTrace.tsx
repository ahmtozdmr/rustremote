import { useEffect, useMemo, useState } from "react";
import { api, errorText, type TreeNode } from "../api";
import { getLang, t, useLang } from "../i18n";
import type { MonitorTarget } from "../monitor";
import { addNews, isSilent, newTrace, resultText, shownHops, timeText, traceText, TRIES, type Trace, type TraceHop } from "../trace";
import { danger, Frame, plain, primary } from "./BulkCommand";
import HostPicker from "./HostPicker";

const GRID = "grid grid-cols-[2.5rem_minmax(7.5rem,10rem)_minmax(0,1fr)_repeat(3,4.5rem)] items-baseline gap-x-3 px-3";
const RESULT: Partial<Record<Trace["state"], string>> = { running: "text-slate-300", stopped: "text-slate-300", reached: "text-emerald-400", lost: "text-amber-400" };

function Time({ value }: { value: number | null | undefined }) {
  if (value === undefined) return <span className="text-right text-slate-600">…</span>;
  return <span className={`text-right tabular-nums ${value === null ? "text-slate-500" : ""}`}>{value === null ? "*" : timeText(value)}</span>;
}

function Hop({ hop, nameOf }: { hop: TraceHop; nameOf: (address: string) => string }) {
  const names = hop.from.map(nameOf).filter(Boolean).join(", ");
  return (
    <li className={`${GRID} py-1`} data-trace-hop={hop.hop}>
      <span className="tabular-nums text-slate-500">{hop.hop}</span>
      {hop.from.length > 0 ? <span className="select-text break-words tabular-nums">{hop.from.join(", ")}</span> : <span className="text-slate-500">{t(isSilent(hop) ? "trace.silent" : "trace.waiting")}</span>}
      <span className="select-text truncate text-slate-300" title={names}>{names}</span>
      {hop.times.map((time, i) => <Time key={i} value={time} />)}
    </li>
  );
}

interface Props {
  /** Saved hosts and folders, for the search and the names of the hops. */
  nodes: TreeNode[];
  /** Those of them that can be traced. */
  targetsOf: (nodes: TreeNode[]) => MonitorTarget[];
  /** Traced at once; without it the window asks. */
  target: MonitorTarget | null;
  onClose: () => void;
}

/** The way to a host, hop by hop, as the answers arrive. */
export default function RouteTrace({ nodes, targetsOf, target, onClose }: Props) {
  useLang();
  // A new object for every run, also of the same host.
  const [run, setRun] = useState(target && { target, at: Date.now() });
  const [trace, setTrace] = useState(newTrace);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!run) return;
    let live = true;
    setTrace(newTrace);
    setError(null);
    api
      .traceStart(run.target.protocol, run.target.host, (news) => {
        if (live) setTrace((old) => (old.state === "stopped" ? old : addNews(old, news)));
      })
      .catch((err: unknown) => {
        if (live) setError(errorText(err));
      });
    return () => {
      live = false;
      void api.traceStop().catch(() => undefined);
    };
  }, [run]);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);
  const saved = useMemo(() => new Map(nodes.filter((node) => !node.isFolder && node.host).map((node) => [node.host, node.name])), [nodes]);
  /** Name in the list of hosts, name of the name server, or both. */
  const nameOf = (address: string) => {
    const [own, dns] = [saved.get(address), trace.names[address]];
    return own && own !== address ? (dns && dns !== own ? `${own} (${dns})` : own) : (dns ?? "");
  };
  const search = (
    <HostPicker nodes={nodes} targetsOf={targetsOf} onPick={([picked]) => picked && setRun({ target: picked, at: Date.now() })} label={t("trace.search")} action="trace.pick" autoFocus={!target} />
  );
  const close = <button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>;
  if (!run)
    return (
      <Frame title={t("trace.title")} onClose={onClose} footer={close}>
        {search}
        <p className="flex-1 text-slate-400">{t("trace.empty")}</p>
      </Frame>
    );

  const { name } = run.target;
  const running = trace.state === "running" && !error;
  const { shown, silent } = shownHops(trace);
  const copy = () =>
    void navigator.clipboard
      .writeText(traceText(trace, name, nameOf, new Date(run.at).toLocaleString(getLang(), { dateStyle: "short", timeStyle: "short" }), t))
      .then(() => setCopied(true))
      .catch(() => undefined);
  const where = [trace.host, trace.address].filter((part, i, all) => part && part !== name && all.indexOf(part) === i).join(", ");
  return (
    <Frame
      title={`${t("trace.title")}: ${name}`}
      onClose={onClose}
      side={where && <span className="select-text truncate text-xs tabular-nums text-slate-400" data-trace-address>{where}</span>}
      footer={
        <>
          <button type="button" className={plain} data-trace-copy disabled={trace.hops.length === 0} onClick={copy}>{copied ? `✓ ${t("common.copied")}` : t("trace.copy")}</button>
          {running ? (
            <button type="button" className={danger} data-trace-stop onClick={() => { setTrace((old) => ({ ...old, state: "stopped" })); void api.traceStop().catch(() => undefined); }}>{t("trace.stop")}</button>
          ) : (
            <button type="button" className={plain} data-trace-again onClick={() => setRun({ target: run.target, at: Date.now() })}>{t("trace.again")}</button>
          )}
          {close}
        </>
      }
    >
      {search}
      <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800 text-xs">
        <div className={`${GRID} shrink-0 border-b border-slate-800 py-1.5 text-[11px] text-slate-500`}>
          <span>{t("trace.col_hop")}</span>
          <span>{t("trace.col_address")}</span>
          <span>{t("trace.col_name")}</span>
          {Array.from({ length: TRIES }, (_, i) => <span key={i} className="text-right">{t("trace.col_time", { n: i + 1 })}</span>)}
        </div>
        <ul className="min-h-0 flex-1 overflow-y-auto py-1">
          {shown.map((hop) => <Hop key={hop.hop} hop={hop} nameOf={nameOf} />)}
          {silent && (
            <li className={`${GRID} py-1 text-slate-500`} data-trace-silent>
              <span className="whitespace-nowrap tabular-nums">{silent.from === silent.to ? silent.from : `${silent.from}\u2013${silent.to}`}</span>
              <span>{t(running ? "trace.waiting" : "trace.silent")}</span>
            </li>
          )}
        </ul>
      </div>
      <div className="shrink-0 space-y-1">
        <p role="status" className={`select-text ${error ? "text-red-400" : (RESULT[trace.state] ?? "text-red-400")}`} data-trace-result={error ? "error" : trace.state}>{error ?? resultText(trace, t)}</p>
        {trace.state === "reached" && shown.some(isSilent) && <p className="text-xs text-slate-500">{t("trace.silent_note")}</p>}
      </div>
    </Frame>
  );
}
