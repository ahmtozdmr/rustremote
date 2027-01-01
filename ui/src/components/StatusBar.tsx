import { useEffect, useState } from "react";
import { api, type KeyExchange, type NetworkWay, type Protocol } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { getLang, t, useLang } from "../i18n";
import { withKeys } from "../mac";
import { useBulkRun } from "../bulkRunStore";
import { useCapture } from "../captureStore";
import { useConfigDone, useConfigList, useConfigRun } from "../configListStore";
import { useReadRun, type ReadRun } from "../deviceReadStore";
import { useNet } from "../netRunStore";
import { sumUp } from "../monitor";
import { useMonitor } from "../monitorStore";
import { useFileServer } from "../tftpStore";
import { useTunnels } from "../tunnelStore";
import { onNetwork, protocolTag } from "../serial";
import { isThisComputer } from "../address";
import { ageText } from "./TeamDialog";
import { wayIcon, wayText } from "../networkWay";
import { addToTrace, tracePath, type Traces } from "../latencyTrace";
import { useLook } from "../useLook";
import type { TabStatus } from "./TerminalView";

/** Seconds between latency checks; each one is a TCP connect the server can log. */
const LATENCY_INTERVAL_MS = 10_000;
/** The way can change at any time, such as when a VPN connects. */
const WAY_INTERVAL_MS = 10_000;

export interface StatusBarTab {
  key: string;
  title: string;
  protocol: Protocol;
  status: TabStatus;
  host: string;
  /** Null = the protocol's default port. */
  port: number | null;
  /** Speed and format of a serial port; null for other tabs. */
  line: string | null;
  /** Name of the jump server it goes through. */
  via: string | null;
  /** The jump server this computer itself connects to; null without any, or when it is gone. */
  firstJump: { name: string; host: string } | null;
  /** When the running connection was established (ms since the epoch). */
  connectedAt: number | null;
  /** Remote desktop size of an embedded RDP session. */
  resolution: { w: number; h: number } | null;
  /** Null until the server was checked. */
  sftp: boolean | null;
  /** Whether the SFTP panel is open; null when the tab cannot show one. */
  sftpOpen: boolean | null;
  /** Outdated SSH algorithms in use; empty for an up-to-date server. */
  weakCrypto: string[];
  keyExchange: KeyExchange | null;
}

interface Props {
  tab: StatusBarTab | null;
  /** File copies of all tabs, in the middle. */
  copies: React.ReactNode;
  /** What is going on in the terminals: paste, countdown, selected address. */
  terminal: React.ReactNode;
  tabCount: number;
  /** Number of target tabs while broadcast is on. */
  broadcast: number | null;
  passwordless: boolean;
  /** Show where a master password is set. */
  onSetPassword: () => void;
  /** Newer version to announce. */
  /** Label of the notice about a newer version; null = none. */
  update: { label: string; title: string } | null;
  onUpdate: () => void;
  /** Open or close the SFTP panel of the active tab. */
  onSftp: () => void;
  /** Send a Break on the serial port of the active tab. */
  onBreak: () => void;
  /** Show the command running on several hosts. */
  onBulkRun: () => void;
  /** Show the backup of device configurations: the run, or what the daily one has found. */
  onConfig: (what: "run" | "changes" | "failed") => void;
  /** Show the reading of devices for a check or the inventory. */
  onReadRun: (purpose: ReadRun["info"]["purpose"]) => void;
  /** Show the devices whose tables are being read. */
  onNetRun: () => void;
  /** Show the live monitoring, the file server or the tunnels. */
  onNetTool: (kind: "monitor" | "tftp" | "tunnel") => void;
  /** Show the packet capture that runs or waits to be saved. */
  onCapture: () => void;
  /** Session logs of the host in the active SSH tab; `on`: this tab is being logged. Null for other tabs. */
  logs: { on: boolean; onOpen: () => void } | null;
  /** Age of the team lists; null without any. */
  team: { syncedAt: number | null; problem: boolean; todo: number } | null;
  onTeam: () => void;
  /** Split of the active tab; null when it cannot be split. */
  split: { on: boolean; open: boolean; onMenu: (anchor: HTMLElement) => void } | null;
  /** Menu of the workspaces. */
  workspaces: { open: boolean; onMenu: (anchor: HTMLElement) => void };
}

type Latency = { online: boolean; latencyMs: number | null };

/** Kept outside of the component: a tab that comes back still has its line. */
const traces: Traces = new Map();
const traceKey = (protocol: Protocol, host: string, port: number | null | undefined) => `${protocol} ${host} ${port ?? ""}`;

function duration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(Math.floor(s / 3600))}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}

function Duration({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [since]);
  return (
    <span className="tabular-nums" title={t("status.duration")}>
      {duration(now - since)}
    </span>
  );
}

/** How old the team lists are; opens them. */
function TeamAge({ syncedAt, problem, todo, onClick }: { syncedAt: number | null; problem: boolean; todo: number; onClick: () => void }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((n) => n + 1), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  return (
    <button type="button" data-team-status className={`rounded px-1.5 leading-4 hover:bg-slate-800 ${problem ? "text-amber-400" : ""}`} title={t("team.status_hint")} onClick={onClick}>
      {t(problem ? "team.status_problem" : "team.status", { age: ageText(syncedAt) })}
      {todo > 0 && <span className="ml-1.5 text-amber-300">{t("team.status_todo", { n: todo })}</span>}
    </button>
  );
}

/** TCP connect time to the active host, measured only while the window has focus. */
function useLatency(protocol: Protocol | undefined, host: string | undefined, port: number | null | undefined): Latency | null {
  const [latency, setLatency] = useState<Latency | null>(null);
  useEffect(() => {
    setLatency(null);
    if (!protocol || !host || !onNetwork(protocol)) return;
    let disposed = false;
    let busy = false;
    let last = 0;
    const measure = async () => {
      if (busy || !document.hasFocus()) return;
      busy = true;
      last = Date.now();
      try {
        const result = await api.probeEndpoint(protocol, host, port ?? null);
        addToTrace(traces, traceKey(protocol, host, port), result.online ? result.latencyMs : null);
        if (!disposed) setLatency(result);
      } catch {
        if (!disposed) setLatency(null);
      } finally {
        busy = false;
      }
    };
    const onFocus = () => {
      if (Date.now() - last >= LATENCY_INTERVAL_MS) void measure();
    };
    void measure();
    const timer = window.setInterval(() => void measure(), LATENCY_INTERVAL_MS);
    window.addEventListener("focus", onFocus);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      window.removeEventListener("focus", onFocus);
    };
  }, [protocol, host, port]);
  return latency;
}

/** The network adapter that leads to a host; asked again while the window has focus and when `status` changes. */
function useWay(protocol: Protocol | undefined, host: string | undefined, status: TabStatus | undefined): NetworkWay | null {
  const [found, setFound] = useState<{ of: string; way: NetworkWay } | null>(null);
  const of = protocol && host && onNetwork(protocol) ? `${protocol} ${host}` : null;
  useEffect(() => {
    if (!of || !protocol || !host) return;
    let disposed = false;
    let busy = false;
    const ask = async () => {
      if (busy) return;
      busy = true;
      try {
        const way = await api.networkWay(protocol, host);
        if (!disposed) setFound({ of, way });
      } catch {
        if (!disposed) setFound(null);
      } finally {
        busy = false;
      }
    };
    const onFocus = () => void ask();
    void ask();
    const timer = window.setInterval(() => document.hasFocus() && void ask(), WAY_INTERVAL_MS);
    window.addEventListener("focus", onFocus);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      window.removeEventListener("focus", onFocus);
    };
  }, [of, protocol, host, status]);
  // Never the way to the host of the tab before.
  return found && found.of === of ? found.way : null;
}

/** Cable, Wi-Fi, VPN...: what leads to the host, or to its first jump server. */
function WayIcon({ way, jump }: { way: NetworkWay | null; jump: string | null }) {
  const icon = way && wayIcon(way);
  if (!icon) return null;
  const text = wayText(way, jump, t);
  return (
    <span data-way={way.kind} role="img" aria-label={text} title={text} className={icon === "noWay" ? "text-amber-400" : way.kind === "vpn" ? "text-sky-400" : "text-slate-400"}>
      <ChromeIcon name={icon} size={13} />
    </span>
  );
}

function latencyLevel(l: Latency): "good" | "slow" | "bad" {
  if (!l.online || l.latencyMs === null) return "bad";
  if (l.latencyMs <= 80) return "good";
  return l.latencyMs <= 200 ? "slow" : "bad";
}

const LATENCY_COLORS = { good: "text-emerald-400", slow: "text-amber-400", bad: "text-red-400" };
/** The protocol badge takes the colour of the latency beside it. */
const BADGE_COLORS = { good: "bg-emerald-900 text-emerald-300", slow: "bg-amber-900 text-amber-300", bad: "bg-red-900 text-red-300" };

/** Live monitoring, file server and tunnels, while there are any. */
function NetToolButtons({ onNetTool }: { onNetTool: Props["onNetTool"] }) {
  const monitor = useMonitor();
  const server = useFileServer();
  const tunnels = Object.values(useTunnels().live);
  const open = tunnels.filter((tunnel) => tunnel.state === "open").length;
  const waiting = tunnels.some((tunnel) => tunnel.state === "opening");
  const trouble = tunnels.some((tunnel) => tunnel.ask || tunnel.problem || tunnel.state === "lost" || tunnel.state === "failed");
  const { up, down, total, paused } = sumUp(monitor?.rows ?? []);
  const button = "rounded px-1.5 leading-4 tabular-nums hover:brightness-125";
  return (
    <>
      {monitor && (
        <button
          type="button"
          data-status-monitor
          className={`${button} ${!monitor.running || total === 0 ? "bg-slate-800 text-slate-300" : down > 0 ? "bg-red-900 text-red-300" : "bg-sky-900/60 text-sky-200"}`}
          title={t(monitor.running ? "monitor.status_bar_hint" : "monitor.status_bar_ended")}
          onClick={() => onNetTool("monitor")}
        >
          {total === 0 && paused > 0 ? t("monitor.status_bar_paused") : t("monitor.status_bar", { up, n: total })}
        </button>
      )}
      {server && server.state !== "closed" && (
        <button type="button" data-status-tftp className={`${button} bg-amber-900 text-amber-200`} title={t("tftp.status_bar_hint", { device: server.device, time: new Date(server.endsAt).toLocaleTimeString(getLang(), { timeStyle: "short" }) })} onClick={() => onNetTool("tftp")}>
          TFTP
        </button>
      )}
      {tunnels.length > 0 && (
        <button type="button" data-status-tunnels className={`${button} ${trouble ? "bg-amber-900 text-amber-200" : "bg-sky-900/60 text-sky-200"}`} title={t("tunnel.status_bar_hint")} onClick={() => onNetTool("tunnel")}>
          {open > 0 ? t("tunnel.status_bar", { n: open }) : t(waiting ? "tunnel.status_bar_opening" : "tunnel.status_bar_closed")}
        </button>
      )}
    </>
  );
}

/** The backup of device configurations: while it runs, when it is done, and what the daily one has found. */
function ConfigButton({ onClick }: { onClick: Props["onConfig"] }) {
  const list = useConfigList();
  const run = useConfigRun();
  const done = useConfigDone();
  const changed = list?.unseen.length ?? 0;
  const news = changed > 0 || !!list?.unseenProblem;
  if (!run?.running && !news && !done) return null;
  const look = run?.running ? "bg-sky-900/60 text-sky-200" : news ? "bg-amber-900 text-amber-200" : "bg-slate-800 text-slate-300";
  const text = run && (run.running || !news) ? t("config.status_bar", { done: run.rows.filter((r) => r.report).length, n: run.rows.length }) : changed > 0 ? t("daily.status_changed", { n: changed }) : t("daily.status_problem");
  return (
    <button type="button" data-status-config className={`rounded px-1.5 leading-4 tabular-nums ${look} hover:brightness-125`} title={t(run?.running || !news ? "config.status_bar_hint" : "daily.status_hint")} onClick={() => onClick(run?.running || !news ? "run" : changed > 0 ? "changes" : "failed")}>
      {text}
    </button>
  );
}

/** The last checks as a line, in the colour of the latest one. */
function Trace({ past }: { past: (number | null)[] }) {
  return (
    <svg width="60" height="12" viewBox="-1 -1 60 12" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" role="img" aria-label={t("status.trace", { n: past.length })} data-trace={past.length}>
      <path d={tracePath(past, 58, 10)} />
    </svg>
  );
}

/** Thin bar at the bottom of the window: active connection, latency, tabs and vault. */
export default function StatusBar({ tab, copies, terminal, tabCount, broadcast, passwordless, onSetPassword, update, onUpdate, onSftp, onBreak, onBulkRun, onConfig, onReadRun, onNetRun, onNetTool, onCapture, logs, team, onTeam, split, workspaces }: Props) {
  useLang();
  const { fresh } = useLook();
  const run = useBulkRun();
  const read = useReadRun();
  const { run: net } = useNet();
  const capture = useCapture();
  const latency = useLatency(tab?.via ? undefined : tab?.protocol, tab?.host, tab?.port);
  // Behind a jump server the way of this computer ends there.
  const way = useWay(tab?.firstJump ? "ssh" : tab?.via ? undefined : tab?.protocol, tab?.firstJump ? tab.firstJump.host : tab?.host, tab?.status);
  const address = tab && (tab.line ? `${tab.host} · ${tab.line}` : tab.port ? `${tab.host}:${tab.port}` : tab.host);
  const past = fresh && tab && !tab.via ? (traces.get(traceKey(tab.protocol, tab.host, tab.port)) ?? []) : [];
  const ssh = tab?.protocol === "ssh" || tab?.protocol === "sftp";
  const exchange = tab?.keyExchange ? t("status.key_exchange", { algorithm: tab.keyExchange.algorithm }) : "";
  return (
    <footer className="app-status flex h-6 shrink-0 items-center gap-3 overflow-hidden whitespace-nowrap border-t border-slate-800 bg-slate-900 px-2.5 text-[11px] text-slate-400">
      {tab && (
        <>
          <span className="flex min-w-0 items-center gap-1.5">
            <span className="truncate text-slate-300">{tab.title}</span>
            {address !== tab.title && <span className="truncate text-slate-500">{address}</span>}
            {tab.via && <span data-status-via className="truncate text-sky-400" title={t("jump.status_hint")}>{t("jump.via", { name: tab.via })}</span>}
          </span>
          <span className="flex shrink-0 items-center gap-1.5" title={latency ? [t("status.latency"), past.length > 1 && t("status.trace", { n: past.length })].filter(Boolean).join("\n") : undefined}>
            <span className={`rounded px-1 text-[10px] font-semibold leading-4 ${latency ? BADGE_COLORS[latencyLevel(latency)] : "bg-slate-700/60 text-slate-300"}`}>{protocolTag(tab.protocol)}</span>
            {latency && past.length > 1 && (
              <span className={LATENCY_COLORS[latencyLevel(latency)]}>
                <Trace past={past} />
              </span>
            )}
            {latency && (
              <span className={`tabular-nums ${LATENCY_COLORS[latencyLevel(latency)]}`}>
                {latency.online && latency.latencyMs !== null ? `${latency.latencyMs || "<1"} ms` : t("status.no_reply")}
              </span>
            )}
          </span>
          <WayIcon way={way} jump={tab.firstJump?.name ?? null} />
          {tab.status === "connected" && tab.connectedAt !== null && <Duration since={tab.connectedAt} />}
          {tab.protocol === "rdp" && tab.resolution && (
            <span className="tabular-nums" title={t("status.resolution")}>
              {tab.resolution.w}×{tab.resolution.h}
            </span>
          )}
        </>
      )}
      {copies}
      <span className="flex shrink-0 items-center gap-3">
        {terminal}
        {ssh && tab?.status === "connected" && tab.weakCrypto.length > 0 && (
          <span className="text-amber-400" title={[t("status.weak_crypto_hint", { algorithms: tab.weakCrypto.join(", ") }), exchange].filter(Boolean).join("\n")}>
            {t("status.weak_crypto")}
          </span>
        )}
        {/* An old server has its own note above; everything else here is information, no warning. */}
        {ssh && tab?.status === "connected" && tab.weakCrypto.length === 0 && tab.keyExchange && (
          <span
            data-key-exchange
            className={`flex items-center gap-1 ${tab.keyExchange.postQuantum ? "text-emerald-400" : "text-slate-500"}`}
            title={`${exchange}\n${t(tab.keyExchange.postQuantum ? "status.post_quantum_hint" : "status.classic_hint")}`}
          >
            <ChromeIcon name="lock" size={11} />
            {t(tab.keyExchange.postQuantum ? "status.post_quantum" : "status.classic")}
          </span>
        )}
        {tab?.protocol === "vnc" && tab.status === "connected" && !isThisComputer(tab.host) && (
          <span className="text-amber-400" data-unencrypted title={t("status.unencrypted_hint")}>
            {t("status.unencrypted")}
          </span>
        )}
        {ssh && tab?.status === "connected" && tab.sftp === false && <span className="text-slate-500">{t("status.sftp_no")}</span>}
        {broadcast !== null && <span className="font-semibold text-red-400">{t("status.broadcast", { n: broadcast })}</span>}
        {run && (
          <button
            type="button"
            className={`rounded px-1.5 leading-4 tabular-nums ${run.held ? "bg-amber-900 text-amber-200" : run.running ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-300"} hover:brightness-125`}
            title={t("run.status_bar_hint")}
            onClick={onBulkRun}
          >
            {t("run.status_bar", { done: run.rows.filter((r) => r.result).length, n: run.rows.length })}
          </button>
        )}
        <ConfigButton onClick={onConfig} />
        {team && <TeamAge {...team} onClick={onTeam} />}
        {read && (
          <button
            type="button"
            data-read-run
            className={`rounded px-1.5 leading-4 tabular-nums ${read.running ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-300"} hover:brightness-125`}
            title={t("read.status_bar_hint")}
            onClick={() => onReadRun(read.info.purpose)}
          >
            {t("read.status_bar", { done: read.rows.filter((r) => r.report).length, n: read.rows.length })}
          </button>
        )}
        {/* Only while it runs: the result waits in its window. The panel shows one device itself. */}
        {net?.running && net.scope === "where" && (
          <button type="button" data-net-run className="rounded bg-sky-900/60 px-1.5 leading-4 tabular-nums text-sky-200 hover:brightness-125" title={t("where.status_bar_hint")} onClick={onNetRun}>
            {t("where.reading", { done: net.rows.filter((r) => r.report).length, n: net.rows.length })}
          </button>
        )}
        <NetToolButtons onNetTool={onNetTool} />
        {capture && (
          <button
            type="button"
            className={`rounded px-1.5 leading-4 tabular-nums ${capture.running ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-300"} hover:brightness-125`}
            title={t("cap.status_bar_hint")}
            onClick={onCapture}
          >
            {t("cap.status_bar", { n: capture.packets })}
          </button>
        )}
        <span>{t("status.tabs", { n: tabCount })}</span>
        {passwordless ? (
          <button type="button" data-passwordless className="rounded bg-amber-900/50 px-1.5 leading-4 text-amber-200 hover:brightness-125" title={t("status.passwordless_hint")} onClick={onSetPassword}>
            {t("status.passwordless")}
          </button>
        ) : (
          <span>{t("status.unlocked")}</span>
        )}
        {update && (
          <button type="button" className="rounded bg-sky-900/60 px-1.5 leading-4 tabular-nums text-sky-200 hover:bg-sky-800" title={update.title} onClick={onUpdate}>
            ↑ {update.label}
          </button>
        )}
        {logs && (
          <button
            type="button"
            aria-label={t(logs.on ? "status.logs_on" : "status.logs")}
            className="flex items-center gap-1 rounded px-1 leading-4 text-slate-400 hover:bg-slate-800 hover:text-slate-200"
            title={t(logs.on ? "status.logs_on" : "status.logs")}
            onClick={logs.onOpen}
          >
            <ChromeIcon name="log" size={14} />
            {logs.on && <span className="h-1.5 w-1.5 rounded-full bg-red-500" />}
          </button>
        )}
        <button
          type="button"
          aria-label={t("workspace.menu")}
          aria-haspopup="menu"
          aria-expanded={workspaces.open}
          className={`rounded px-1 leading-4 text-slate-400 hover:bg-slate-800 hover:text-slate-200 ${workspaces.open ? "bg-slate-800" : ""}`}
          title={t("workspace.menu")}
          onClick={(e) => workspaces.onMenu(e.currentTarget)}
        >
          <ChromeIcon name="workspaces" size={14} />
        </button>
        {split && (
          <button
            type="button"
            aria-label={t("split.menu")}
            aria-haspopup="menu"
            aria-expanded={split.open}
            className={`rounded px-1 leading-4 hover:bg-slate-800 hover:text-slate-200 ${split.on ? "text-sky-400" : "text-slate-400"} ${split.open ? "bg-slate-800" : ""}`}
            title={t("split.menu")}
            onClick={(e) => split.onMenu(e.currentTarget)}
          >
            <ChromeIcon name="splitRow" size={14} />
          </button>
        )}
        {tab?.protocol === "serial" && (
          <button
            type="button"
            className="rounded border border-slate-700 px-2 text-[10px] font-bold leading-4 text-slate-300 hover:bg-slate-800 hover:text-orange-300 disabled:opacity-40"
            title={t("serial.break_hint")}
            disabled={tab.status !== "connected"}
            onClick={onBreak}
          >
            BREAK
          </button>
        )}
        {tab && tab.sftpOpen !== null && (
          <button
            type="button"
            aria-pressed={tab.sftpOpen}
            className={`rounded border px-2 text-[10px] font-bold leading-4 ${
              tab.sftpOpen ? "border-teal-800 bg-teal-800 text-teal-200" : "border-slate-700 text-slate-300 hover:bg-slate-800 hover:text-teal-300"
            }`}
            title={withKeys(`${t(tab.sftpOpen ? "tabmenu.sftp_close" : "tabmenu.sftp_open")} (Ctrl+Shift+S)`)}
            onClick={onSftp}
          >
            SFTP
          </button>
        )}
      </span>
    </footer>
  );
}
