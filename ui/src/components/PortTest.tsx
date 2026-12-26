import { useState, type FormEvent } from "react";
import { api, errorText, type PortResult } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { looksLikeSubnet } from "../ipScan";
import { serviceOf } from "../services";
import Movable from "./Movable";
import CopyButton from "./CopyButton";

const COMMON_PORTS = [22, 80, 443, 445, 3389, 1433, 3306];

const DOT: Record<PortResult["state"], string> = {
  open: "bg-emerald-400",
  closed: "bg-red-500",
  timeout: "bg-amber-400",
};
const TEXT: Record<PortResult["state"], string> = {
  open: "text-emerald-400",
  closed: "text-red-400",
  timeout: "text-amber-400",
};

const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";

function describe(r: PortResult): string {
  if (r.state === "open") return t("port.open", { ms: r.latencyMs || "<1" });
  return t(r.state === "closed" ? "port.closed" : "port.timeout");
}

/** TCP port test form with its results; used in the Tools panel and in a dialog. */
export function PortTestForm({ host: initialHost = "", ports: initialPorts = "", autoFocus, onFirewall, onScan }: { host?: string; ports?: string; autoFocus?: boolean; onFirewall?: (host: string, port: number) => void; /** A subnet was typed instead of a host. */ onScan: (start: { range: string; ports: string }) => void }) {
  const [host, setHost] = useState(initialHost);
  const [ports, setPorts] = useState(initialPorts);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<{ host: string; results: PortResult[] } | null>(null);

  const subnet = looksLikeSubnet(host);
  const typed = ports.split(/[\s,;]+/).filter(Boolean);
  const toggle = (port: number) => {
    const p = String(port);
    setPorts((typed.includes(p) ? typed.filter((x) => x !== p) : [...typed, p]).join(", "));
  };

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (busy) return;
    if (subnet) return onScan({ range: host.trim(), ports });
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const target = host.trim();
      setDone({ host: target, results: await api.portTest(target, ports) });
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  const report = done?.results.map((r) => `${done.host}:${r.port}\t${describe(r)}`).join("\n") ?? "";
  return (
    <form onSubmit={submit} className="space-y-2">
      <input className={input} aria-label={t("port.host")} placeholder={t("port.host")} value={host} spellCheck={false} onChange={(e) => setHost(e.target.value)} />
      <input
        className={input}
        aria-label={t("port.ports")}
        placeholder="22, 443, 8000-8010"
        value={ports}
        autoFocus={autoFocus}
        spellCheck={false}
        onChange={(e) => setPorts(e.target.value)}
      />
      <div className="flex flex-wrap gap-1">
        {COMMON_PORTS.map((p) => {
          const on = typed.includes(String(p));
          return (
            <button
              key={p}
              type="button"
              aria-pressed={on}
              onClick={() => toggle(p)}
              className={`rounded-full border px-2 text-xs leading-5 ${
                on ? "border-sky-600 bg-sky-900/60 text-sky-200" : "border-slate-700 text-slate-400 hover:border-slate-500 hover:text-slate-200"
              }`}
            >
              {p}
            </button>
          );
        })}
      </div>
      <button
        type="submit"
        disabled={busy || !host.trim() || (typed.length === 0 && !subnet)}
        className="w-full rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
      >
        {busy ? t("port.running") : t(subnet ? "scan.open_window" : "port.run")}
      </button>
      {error && <p className="select-text break-words text-red-400">{error}</p>}
      {done && (
        <div className="rounded-md border border-slate-800 bg-slate-950 p-2">
          <div className="mb-1 flex items-center gap-2 text-xs text-slate-500">
            <span className="min-w-0 flex-1 truncate">{done.host}</span>
            <CopyButton text={report} />
          </div>
          <ul className="max-h-56 select-text space-y-0.5 overflow-y-auto text-[13px]">
            {done.results.map((r) => (
              <li key={r.port} className="flex items-center gap-2" title={r.reason ?? undefined}>
                <span className={`h-2 w-2 shrink-0 rounded-full ${DOT[r.state]}`} />
                <span className="w-12 font-mono tabular-nums">{r.port}</span>
                <span className={TEXT[r.state]}>{describe(r)}</span>
                {r.state === "open" && serviceOf(r.port) && <span className="truncate text-xs text-slate-500" title={t("port.usual")}>{serviceOf(r.port)}</span>}
                {r.state === "timeout" && onFirewall && (
                  <button type="button" className="ml-auto shrink-0 rounded px-1.5 text-xs text-sky-400 hover:bg-slate-800" onClick={() => onFirewall(done.host, r.port)}>
                    {t("fw.from_port_test")}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
    </form>
  );
}

export default function PortTestDialog({ title, host, port, onFirewall, onScan, onClose }: { title: string; host: string; port: number | null; onFirewall: (host: string, port: number) => void; onScan: (start: { range: string; ports: string }) => void; onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  return (
    // The press counts, not the click: moving the window or marking a result may end out here.
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable role="dialog" aria-label={t("port.title")} onMouseDown={(e) => e.stopPropagation()} className="w-[24rem] rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="mb-3 flex items-center gap-2">
          <h2 className="min-w-0 flex-1 truncate font-semibold">
            {t("port.title")} <span className="font-normal text-slate-500">{title}</span>
          </h2>
          <button type="button" className="rounded px-1.5 text-slate-400 hover:bg-slate-800" title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        </div>
        <PortTestForm host={host} ports={port ? String(port) : ""} autoFocus onFirewall={onFirewall} onScan={onScan} />
      </Movable>
    </div>
  );
}
