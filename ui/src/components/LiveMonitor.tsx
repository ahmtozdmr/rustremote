import { memo, useEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { brokenIp } from "../address";
import type { MonitorPacket, TreeNode } from "../api";
import { getLang, t, useLang } from "../i18n";
import { allGone, average, downTime, durationText, eventLog, EVERY_SECS, isUsual, lossText, PING_HEADERS, PING_SIZES, pingSize, MAX_PING_SIZE, reportText, rowState, STRIP_LENGTH, sumUp, type MonitorRow, type MonitorTarget, type RowState } from "../monitor";
import { clearMonitor, dropFromMonitor, monitorRecord, pauseMonitor, restartMonitor, resumeMonitor, setAlerts, setMonitorPace, setMonitorPacket, stopMonitor, useAlerts, useMonitor } from "../monitorStore";
import { danger, Frame, plain, primary, quiet } from "./BulkCommand";
import HostPicker from "./HostPicker";
import { Check } from "./settingsForm";

const DOT: Record<RowState, string> = {
  up: "bg-emerald-400",
  shaky: "bg-amber-400",
  down: "bg-red-500",
  waiting: "bg-slate-600",
  paused: "bg-slate-700",
};
/** Columns of the list; the chart is left out in a narrow window. */
const GRID = "grid grid-cols-[0.75rem_minmax(8rem,1.4fr)_5.5rem_4.5rem_3.5rem_minmax(6rem,1fr)_minmax(7rem,1.2fr)_6.75rem] items-center gap-x-3 px-3";
const LOG_SHOWN = 100;

const clock = (at: number) => new Date(at).toLocaleTimeString(getLang(), { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const ms = (value: number) => (value < 1 ? "<1 ms" : `${Math.round(value)} ms`);

/** The latest answers: height = time, red = none. */
function Strip({ values }: { values: (number | null)[] }) {
  const top = Math.max(20, ...values.map((v) => v ?? 0));
  return (
    <svg viewBox={`0 0 ${STRIP_LENGTH * 3} 16`} className="h-4 w-full max-w-40" preserveAspectRatio="none" aria-hidden="true">
      {values.map((v, i) => {
        const height = v === null ? 16 : Math.max(2, (v / top) * 14);
        return <rect key={i} x={(STRIP_LENGTH - values.length + i) * 3} y={16 - height} width="2" height={height} className={v === null ? "fill-red-500" : "fill-emerald-500"} />;
      })}
    </svg>
  );
}

/** What happened last, or for how long it has been silent. */
function history(row: MonitorRow, now: number): string {
  const last = row.outages.at(-1);
  if (!last) return "";
  if (last.to === null) return t(last.from === row.since ? "monitor.silent_since_start" : "monitor.down_since", { time: clock(last.from), duration: durationText(now - last.from, t) });
  if (last.cut) return t("monitor.cut_at", { time: clock(last.to), duration: durationText(last.to - last.from, t) });
  return row.outages.length > 1
    ? t("monitor.outages", { n: row.outages.length, duration: durationText(downTime(row, now), t), time: clock(last.to) })
    : t("monitor.back_at", { time: clock(last.to), duration: durationText(last.to - last.from, t) });
}

/** Two bars, or a triangle for a host in pause. */
function PauseIcon({ paused }: { paused: boolean }) {
  return (
    <svg viewBox="0 0 12 12" className="h-3 w-3 fill-current" aria-hidden="true">
      {paused ? <path d="M3 1.5v9l7.5-4.5z" /> : <path d="M2.5 1.5h2.5v9H2.5zM7 1.5h2.5v9H7z" />}
    </svg>
  );
}

/** `now` only changes for hosts that are down, so the others are not drawn every second. */
const Row = memo(function Row({ row, now, running }: { row: MonitorRow; now: number; running: boolean }) {
  const state = rowState(row);
  const { target, last } = row;
  const mean = average(row);
  let answer = "";
  if (state === "paused") answer = t("monitor.paused");
  else if (last?.noName) answer = t(brokenIp(target.host) ? "monitor.bad_ip" : "monitor.no_name");
  else if (last?.tooBig) answer = t("monitor.too_big");
  else if (state === "down" || state === "shaky") answer = t("monitor.no_answer");
  else if (last?.ok) answer = last.ms === null ? t("monitor.refused") : ms(last.ms);
  const color = { up: "text-slate-200", shaky: "text-amber-400", down: "text-red-400", waiting: "text-slate-500", paused: "text-slate-500" }[state];
  return (
    <li className={`${GRID} py-1 hover:bg-slate-800/60 [content-visibility:auto] [contain-intrinsic-size:auto_2.25rem]`} data-monitor-row={target.name} data-state={state}>
      <span className={`h-2 w-2 rounded-full ${DOT[state]}`} title={t(`monitor.state_${state}`)} />
      <span className="min-w-0">
        <span className="block truncate" title={target.name}>{target.name}</span>
        {target.host !== target.name && <span className="block truncate font-mono text-[11px] text-slate-500">{target.host}</span>}
      </span>
      <span className={`truncate tabular-nums ${color}`} title={state === "paused" ? undefined : last?.tooBig ? t("monitor.too_big_hint") : last?.by === "port" ? t("monitor.by_port_hint") : undefined}>
        {answer || "…"}
        {state !== "paused" && last?.by === "port" && <span className="block text-[10px] text-slate-500">{t("monitor.by_port")}</span>}
      </span>
      <span className="tabular-nums text-slate-400" title={mean === null ? undefined : t("monitor.max", { ms: ms(row.max) })}>{mean === null ? "–" : ms(mean)}</span>
      <span className={`tabular-nums ${row.lost > 0 ? "text-amber-400" : "text-slate-500"}`} title={t("monitor.loss_hint", { lost: row.lost, asked: row.asked })}>%{lossText(row)}</span>
      <Strip values={row.strip} />
      <span className={`truncate text-[11px] ${state === "down" ? "text-red-400" : "text-slate-400"}`} title={history(row, now)}>{history(row, now)}</span>
      <span className="flex items-center justify-end gap-1.5">
      {running && (
        <button type="button" data-monitor-pause className="rounded border border-slate-700 p-1 text-slate-400 hover:border-slate-500 hover:bg-slate-800 hover:text-slate-200" title={t(row.paused ? "monitor.resume_named" : "monitor.pause_named", { name: target.name })} aria-label={t(row.paused ? "monitor.resume_named" : "monitor.pause_named", { name: target.name })} onClick={() => (row.paused ? resumeMonitor : pauseMonitor)([target.id])}>
          <PauseIcon paused={row.paused} />
        </button>
      )}
      <button type="button" data-monitor-drop className="rounded border border-slate-700 px-2 py-0.5 text-[11px] text-slate-400 hover:border-slate-500 hover:bg-slate-800 hover:text-slate-200" title={t("monitor.drop_named", { name: target.name })} aria-label={t("monitor.drop_named", { name: target.name })} onClick={() => dropFromMonitor([target.id])}>
        {t("monitor.drop")}
      </button>
      </span>
    </li>
  );
});

/** Size of the ping and whether routers may split it. */
function PacketChoice({ packet, disabled }: { packet: MonitorPacket; disabled: boolean }) {
  const [text, setText] = useState(String(packet.size));
  const size = pingSize(text);
  async function change(patch: Partial<MonitorPacket>) {
    const next = { ...packet, ...(size === null ? {} : { size }), ...patch };
    if (next.size === packet.size && next.dontFragment === packet.dontFragment) return setText(String(packet.size));
    if (monitorRecord() && !(await ask(t("monitor.packet_confirm"), { title: "RustRemote", kind: "warning", okLabel: t("monitor.packet_restart"), cancelLabel: t("common.cancel") }))) return setText(String(packet.size));
    setMonitorPacket(next);
  }
  return (
    <>
      <label className="flex items-center gap-2" title={t("monitor.size_hint", { max: MAX_PING_SIZE })}>
        {t("monitor.size")}
        <input
          data-monitor-size
          inputMode="numeric"
          list="monitor-sizes"
          className={`w-20 rounded-md border bg-slate-950 px-2 py-0.5 tabular-nums outline-none focus:border-sky-500 disabled:opacity-50 ${size === null ? "border-red-500" : "border-slate-700"}`}
          value={text}
          disabled={disabled}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => void change({})}
          onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        />
        <datalist id="monitor-sizes">
          {PING_SIZES.map((n) => <option key={n} value={n} />)}
        </datalist>
        {t("monitor.bytes")}
      </label>
      <label className="flex items-center gap-1.5" title={t("monitor.df_hint")}>
        <Check checked={packet.dontFragment} disabled={disabled} onChange={(on) => void change({ dontFragment: on })} />
        {t("monitor.df")}
      </label>
    </>
  );
}

interface Props {
  /** Saved hosts and folders, for the search. */
  nodes: TreeNode[];
  /** Those of them that can be watched. */
  targetsOf: (nodes: TreeNode[]) => MonitorTarget[];
  onAdd: (targets: MonitorTarget[]) => void;
  onClose: () => void;
}

/** Which hosts answer right now, who was gone and for how long. */
export default function LiveMonitor({ nodes, targetsOf, onAdd, onClose }: Props) {
  useLang();
  const monitor = useMonitor();
  const alerts = useAlerts();
  const [onlyBad, setOnlyBad] = useState(false);
  const [copied, setCopied] = useState(false);
  const [clockNow, setClockNow] = useState(Date.now);
  const running = !!monitor?.running;
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => setClockNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);
  const rows = useMemo(() => monitor?.rows ?? [], [monitor]);
  const log = useMemo(() => eventLog(rows), [rows]);
  const ids = rows.map((r) => r.target.id).join("\n");
  const watched = useMemo(() => new Set(ids.split("\n")), [ids]);
  const list = useRef<HTMLUListElement>(null);
  const count = useRef(0);
  useEffect(() => {
    // Show the hosts that were just added.
    if (rows.length > count.current) list.current?.lastElementChild?.scrollIntoView({ block: "nearest" });
    count.current = rows.length;
  }, [rows.length]);
  const addHost = <HostPicker nodes={nodes} targetsOf={targetsOf} known={watched} onPick={onAdd} label={t("monitor.add")} action="monitor.add_address" autoFocus />;

  if (!monitor)
    return (
      <Frame title={t("monitor.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        {addHost}
        <p className="flex-1 text-slate-400">{t("monitor.empty")}</p>
      </Frame>
    );

  const now = Math.max(clockNow, monitor.startedAt);
  const end = monitor.stoppedAt ?? now;
  const { total, up, down, paused } = sumUp(rows);
  const shown = onlyBad ? rows.filter((r) => !["up", "paused"].includes(rowState(r)) || r.outages.length > 0) : rows;
  const copy = () =>
    void navigator.clipboard
      .writeText(reportText(rows, monitor.startedAt, monitor.stoppedAt ?? Date.now(), monitor.everySecs, monitor.packet, t, getLang()))
      .then(() => setCopied(true))
      .catch(() => undefined);

  return (
    <Frame
      title={t("monitor.title")}
      onClose={onClose}
      side={
        <span className="flex shrink-0 items-center gap-3 text-xs tabular-nums text-slate-400">
          <span className={`rounded-full px-2 py-0.5 text-sm font-semibold ${total === 0 ? "bg-slate-800 text-slate-300" : down > 0 ? "bg-red-900 text-red-300" : "bg-emerald-900 text-emerald-300"}`} data-monitor-sum>
            {total === 0 && paused > 0 ? t("monitor.all_paused") : t("monitor.sum", { up, n: total })}
          </span>
          {paused > 0 && total > 0 && <span data-monitor-paused>{t("monitor.sum_paused", { n: paused })}</span>}
          {running ? durationText(end - monitor.startedAt, t) : t("monitor.stopped", { duration: durationText(end - monitor.startedAt, t) })}
        </span>
      }
      footer={
        <>
          <p className="mr-auto text-xs text-slate-500">{t(running ? "monitor.goes_on" : "monitor.kept")}</p>
          <button type="button" className={plain} data-monitor-copy disabled={rows.length === 0} onClick={copy}>{copied ? `✓ ${t("common.copied")}` : t("monitor.copy")}</button>
          {running ? (
            <button type="button" className={danger} onClick={stopMonitor}>{t("monitor.stop")}</button>
          ) : (
            <>
              <button type="button" className={quiet} onClick={() => { clearMonitor(); onClose(); }}>{t("monitor.clear")}</button>
              <button type="button" className={plain} onClick={restartMonitor}>{t("monitor.again")}</button>
            </>
          )}
          <button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      {addHost}
      <div className="flex flex-wrap items-center gap-x-5 gap-y-2 text-xs text-slate-300">
        <label className="flex items-center gap-2">
          {t("monitor.every")}
          <select className="rounded-md border border-slate-700 bg-slate-950 px-2 py-0.5 outline-none" value={monitor.everySecs} disabled={!running} onChange={(e) => setMonitorPace(Number(e.target.value))}>
            {EVERY_SECS.map((n) => (
              <option key={n} value={n}>{t("monitor.dur_s", { s: n })}</option>
            ))}
          </select>
        </label>
        <PacketChoice key={`${monitor.packet.size} ${monitor.packet.dontFragment}`} packet={monitor.packet} disabled={!running} />
        <label className="flex items-center gap-1.5"><Check checked={alerts.up} onChange={(on) => setAlerts({ up: on })} />{t("monitor.tell_up")}</label>
        <label className="flex items-center gap-1.5"><Check checked={alerts.down} onChange={(on) => setAlerts({ down: on })} />{t("monitor.tell_down")}</label>
        <label className="flex items-center gap-1.5"><Check checked={alerts.sound} disabled={!alerts.up && !alerts.down} onChange={(on) => setAlerts({ sound: on })} />{t("monitor.sound")}</label>
        <label className="ml-auto flex items-center gap-1.5"><Check checked={onlyBad} onChange={setOnlyBad} />{t("monitor.only_bad")}</label>
      </div>
      {!isUsual(monitor.packet) && <p className="text-xs text-slate-400" data-monitor-packet-note>{t(monitor.packet.dontFragment ? "monitor.packet_note_df" : "monitor.packet_note", { size: monitor.packet.size, total: monitor.packet.size + PING_HEADERS })}</p>}
      {monitor.error && <p role="alert" className="select-text text-red-400">{monitor.error}</p>}
      {running && allGone(rows) && <p role="alert" className="rounded-md bg-amber-900 px-3 py-1.5 text-amber-200">{t("monitor.all_gone")}</p>}
      <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800 text-xs">
        <div className={`${GRID} shrink-0 border-b border-slate-800 py-1.5 text-[11px] text-slate-500`}>
          <span />
          <span>{t("monitor.col_host")}</span>
          <span>{t("monitor.col_now")}</span>
          <span>{t("monitor.col_average")}</span>
          <span>{t("monitor.col_loss")}</span>
          <span>{t("monitor.col_latest")}</span>
          <span>{t("monitor.col_outage")}</span>
          {running && rows.length > 1 ? (
            <button type="button" data-monitor-pause-all className="justify-self-end whitespace-nowrap rounded px-1 text-slate-400 hover:bg-slate-800 hover:text-slate-200" onClick={() => (total > 0 ? pauseMonitor : resumeMonitor)(rows.map((r) => r.target.id))}>
              {t(total > 0 ? "monitor.pause_all" : "monitor.resume_all")}
            </button>
          ) : <span />}
        </div>
        <ul ref={list} className="min-h-0 flex-1 overflow-y-auto py-1">
          {shown.map((row) => (
            <Row key={row.target.id} row={row} now={row.down ? end : 0} running={running} />
          ))}
          {shown.length === 0 && <li className="px-3 py-2 text-slate-500">{t("monitor.none_bad")}</li>}
        </ul>
      </div>
      <div className="h-32 shrink-0 overflow-y-auto rounded-lg border border-slate-800 px-3 py-2 text-xs" data-monitor-log>
        {log.length === 0 && <p className="text-slate-500">{t("monitor.log_empty")}</p>}
        <ul className="select-text space-y-0.5">
          {log.slice(0, LOG_SHOWN).map((entry) => (
            <li key={`${entry.id} ${entry.at} ${entry.kind}`} className="flex gap-3">
              <span className="shrink-0 tabular-nums text-slate-500">{clock(entry.at)}</span>
              <span className={{ up: "text-emerald-400", down: "text-red-400", cut: "text-slate-400" }[entry.kind]}>
                {entry.kind === "cut"
                  ? t("monitor.log_cut", { name: entry.name, duration: durationText(entry.ms ?? 0, t) })
                  : entry.kind === "up"
                  ? t("monitor.news_up", { name: entry.name, duration: durationText(entry.ms ?? 0, t) })
                  : t(entry.fromStart ? "monitor.log_from_start" : "monitor.news_down", { name: entry.name })}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </Frame>
  );
}
