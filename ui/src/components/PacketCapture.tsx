import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { brokenIp } from "../address";
import { api, errorText, type CaptureRequest, type Tree } from "../api";
import { captureSaved, clearCapture, startCapture, stopCapture, useCapture, type CaptureRun } from "../captureStore";
import { captureFileName, captureFilter, wantsSsh, type CaptureProtocol, type FilterForm } from "../firewall";
import { getLang, t, useLang } from "../i18n";
import { danger, Frame, plain, primary, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import { CommandLine, Field, useCommand, useFirewall } from "./FirewallQuery";
import { input } from "./nodeFields";

const COUNTS = [50, 200, 500, 1000, 5000];
const SECONDS = [15, 30, 60, 300, 600];

interface Form {
  interface: string;
  vdom: string;
  filter: FilterForm;
  count: number;
  seconds: number;
}

const EMPTY: Form = { interface: "any", vdom: "", filter: { a: "", b: "", port: "", protocol: "any", own: null, withoutSsh: true }, count: 200, seconds: 30 };
/** What was typed last, per firewall. */
const lastForm = new Map<string, Form>();

/** Capture packets on a FortiGate and save them for Wireshark. */
export default function PacketCapture({ start, tree, onClose }: { start: { id: string | null }; tree: Tree; onClose: () => void }) {
  useLang();
  const run = useCapture();
  return run ? <Running run={run} onClose={onClose} /> : <CaptureForm start={start} tree={tree} onClose={onClose} />;
}

function CaptureForm({ start, tree, onClose }: { start: { id: string | null }; tree: Tree; onClose: () => void }) {
  const firewall = useFirewall(tree, start.id, "fortigate");
  const [form, setForm] = useState<Form>(() => lastForm.get(firewall.id) ?? EMPTY);
  const { filter } = form;
  const own = wantsSsh(filter, firewall.port);
  const request: CaptureRequest = {
    interface: form.interface,
    vdom: form.vdom,
    count: form.count,
    filter: captureFilter(own ? { ...filter, withoutSsh: false } : filter, firewall.port),
  };
  const { command, problem } = useCommand(() => api.captureCommand(request), JSON.stringify(request));
  const setFilter = (patch: Partial<FilterForm>) => setForm((f) => ({ ...f, filter: { ...f.filter, ...patch } }));
  const manual = filter.own !== null;
  const badIp = !manual && (brokenIp(filter.a) || brokenIp(filter.b));

  return (
    <Frame
      title={t("cap.title")}
      onClose={onClose}
      footer={
        <>
          <p className="mr-auto max-w-[36rem] text-xs text-slate-500">{t("cap.limits")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.cancel_btn")}</button>
          <button type="submit" form="packet-capture" className={primary} disabled={!command || badIp || !firewall.target}>{t("cap.start")}</button>
        </>
      }
    >
      <form
        id="packet-capture"
        className="grid shrink-0 grid-cols-4 gap-x-3 gap-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!command || !firewall.target) return;
          lastForm.set(firewall.id, form);
          void startCapture(firewall.name, firewall.target, request, form.seconds, command);
        }}
      >
        {firewall.field}
        <Field label={t("cap.interface")} hint={t("cap.interface_hint")}>
          <input className={input} name="interface" spellCheck={false} value={form.interface} onChange={(e) => setForm({ ...form, interface: e.target.value })} />
        </Field>
        <Field label="VDOM" hint={t("fw.vdom_hint")}>
          <input className={input} name="vdom" spellCheck={false} value={form.vdom} onChange={(e) => setForm({ ...form, vdom: e.target.value })} />
        </Field>
        {manual ? (
          <div className="col-span-4">
            <Field label={t("cap.filter")} hint={t("cap.filter_hint")}>
              <input className={`${input} font-mono`} name="filter" spellCheck={false} placeholder="host 10.20.4.15 and (port 443 or icmp)" value={filter.own ?? ""} onChange={(e) => setFilter({ own: e.target.value })} />
            </Field>
          </div>
        ) : (
          <>
            <Field label={t("cap.address")}>
              <input className={input} name="a" spellCheck={false} placeholder="10.20.4.15" value={filter.a} onChange={(e) => setFilter({ a: e.target.value })} />
            </Field>
            <Field label={t("cap.address_two")}>
              <input className={input} name="b" spellCheck={false} placeholder="10.30.1.8" value={filter.b} onChange={(e) => setFilter({ b: e.target.value })} />
            </Field>
            <Field label={t("fw.protocol")}>
              <select className={input} aria-label={t("fw.protocol")} value={filter.protocol} onChange={(e) => setFilter({ protocol: e.target.value as CaptureProtocol })}>
                <option value="any">{t("cap.all")}</option>
                <option value="tcp">TCP</option>
                <option value="udp">UDP</option>
                <option value="icmp">ICMP (ping)</option>
              </select>
            </Field>
            <Field label="Port">
              <input className={input} name="port" inputMode="numeric" disabled={filter.protocol === "icmp"} value={filter.port} onChange={(e) => setFilter({ port: e.target.value.replace(/\D/g, "") })} />
            </Field>
          </>
        )}
        <label className="col-span-2 flex items-center gap-2 text-xs">
          <input type="checkbox" disabled={own} checked={filter.withoutSsh && !own} onChange={(e) => setFilter({ withoutSsh: e.target.checked })} />
          {t("cap.without_ssh", { port: firewall.port })}
        </label>
        <label className="col-span-2 flex items-center gap-2 text-xs">
          <input type="checkbox" checked={manual} onChange={(e) => setFilter({ own: e.target.checked ? captureFilter({ ...filter, withoutSsh: false }, firewall.port) : null })} />
          {t("cap.by_hand")}
        </label>
        <Field label={t("cap.count")}>
          <select className={input} aria-label={t("cap.count")} value={form.count} onChange={(e) => setForm({ ...form, count: Number(e.target.value) })}>
            {COUNTS.map((n) => (
              <option key={n} value={n}>{n}</option>
            ))}
          </select>
        </Field>
        <Field label={t("cap.seconds")}>
          <select className={input} aria-label={t("cap.seconds")} value={form.seconds} onChange={(e) => setForm({ ...form, seconds: Number(e.target.value) })}>
            {SECONDS.map((n) => (
              <option key={n} value={n}>{n < 60 ? t("cap.secs", { n }) : t("cap.mins", { n: n / 60 })}</option>
            ))}
          </select>
        </Field>
      </form>
      {(own || !(filter.withoutSsh || filter.a.trim() || filter.own?.trim())) && <p className="shrink-0 text-xs text-amber-400">{t("cap.ssh_warning")}</p>}
      <CommandLine command={badIp ? null : command} target={firewall.target} problem={badIp ? t("error.bad_ip") : problem} />
      <p className="shrink-0 rounded-md border border-amber-800 bg-amber-900/30 px-3 py-2 text-xs leading-relaxed text-amber-200">{t("cap.real_traffic")}</p>
      <p className="shrink-0 text-xs leading-relaxed text-slate-500">{t("cap.offload")}</p>
      <div className="flex-1" />
    </Frame>
  );
}

const time = (micros: number) => {
  const at = new Date(micros / 1000);
  return `${at.toLocaleTimeString(getLang(), { hour12: false })}.${String(Math.floor(micros / 1000) % 1000).padStart(3, "0")}`;
};

/** Seconds since the start, while it runs. */
function Seconds({ run }: { run: CaptureRun }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return <>{t("cap.running", { n: run.packets, wanted: run.wanted, secs: Math.max(0, Math.round((now - run.startedAt) / 1000)), limit: run.seconds })}</>;
}

/** Why it ended, if not by itself. */
function endText({ result }: CaptureRun): string | null {
  if (!result || result.state === "done") return null;
  if (result.question) return t("run.question", { text: result.question });
  if (result.state === "no_prompt") return t("run.no_prompt");
  if (result.state === "timeout" || result.state === "stopped") return t(`cap.ended_${result.state}`);
  return t(`run.state_${result.state}`);
}

function Running({ run, onClose }: { run: CaptureRun; onClose: () => void }) {
  const { result } = run;
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const id = result?.id ?? null;
  const unsaved = !!id && !run.savedTo;

  async function store() {
    if (!id) return;
    setError(null);
    try {
      const path = await save({ defaultPath: captureFileName(run.name, run.startedAt), filters: [{ name: "Wireshark", extensions: ["pcapng"] }] });
      if (!path) return;
      await api.captureSave(id, path);
      captureSaved(path);
    } catch (err) {
      setError(errorText(err));
    }
  }
  const notes = result
    ? [
        endText(run),
        result.dropped > 0 && t("cap.dropped", { n: result.dropped }),
        result.broken > 0 && t("cap.broken", { n: result.broken }),
        result.cut > 0 && t("cap.cut", { n: result.cut }),
        result.truncated && t("cap.truncated"),
      ].filter(Boolean)
    : [];
  const again = () => (unsaved && !confirming ? setConfirming(true) : clearCapture());
  return (
    <Frame
      title={t("cap.title_of", { name: run.name })}
      onClose={onClose}
      footer={
        run.running ? (
          <>
            <button type="button" className={quiet} onClick={onClose}>{t("cap.background")}</button>
            <button type="button" className={plain} disabled={run.stopping} onClick={stopCapture}>{t(run.stopping ? "cap.stopping" : "run.stop")}</button>
          </>
        ) : (
          <>
            {confirming && <p className="text-xs text-amber-400">{t("cap.discard_confirm")}</p>}
            <button type="button" className={confirming ? danger : quiet} onClick={again}>{t(confirming ? "cap.discard" : "cap.again")}</button>
            <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
            {run.savedTo && id && <button type="button" className={plain} onClick={() => void api.captureOpen(id).catch((err) => setError(errorText(err)))}>{t("cap.open")}</button>}
            {id && <button type="button" data-capture-save className={primary} onClick={() => void store()}>{t("cap.save")}</button>}
          </>
        )
      }
    >
      <CommandLineDone command={run.command} />
      <p role="status" className="shrink-0" data-capture-state={run.running ? "running" : "done"}>
        {run.running ? <Seconds run={run} /> : result && t(result.packets > 0 ? "cap.done" : "cap.none", { n: result.packets })}
      </p>
      {notes.length > 0 && (
        <ul className="shrink-0 space-y-0.5 text-xs text-amber-400">
          {notes.map((note) => (
            <li key={String(note)}>{note}</li>
          ))}
        </ul>
      )}
      {(run.error || error) && <p role="alert" className="shrink-0 select-text whitespace-pre-line text-red-400">{run.error ?? error}</p>}
      {run.savedTo && <p className="shrink-0 select-text break-all text-xs text-slate-400">{t("cap.saved", { path: run.savedTo })}</p>}
      {result && result.other.length > 0 && (
        <div className="max-h-48 shrink-0 overflow-auto rounded-md border border-slate-800 bg-slate-950 p-3 text-xs">
          <p className="mb-1 flex items-center text-slate-500">
            <span className="mr-auto">{t("cap.other")}</span>
            <CopyButton text={result.other.join("\n")} />
          </p>
          <pre className="select-text whitespace-pre-wrap break-all text-slate-300" data-capture-other>{result.other.join("\n")}</pre>
        </div>
      )}
      <div className="min-h-0 flex-1 overflow-auto rounded-md border border-slate-800 text-xs">
        {result && result.listed.length > 0 && (
          <table className="w-full select-text text-left font-mono" data-capture-packets>
            <tbody>
              {result.listed.map((packet, n) => (
                <tr key={n} className="align-top odd:bg-slate-800/30">
                  <td className="whitespace-nowrap px-2 py-0.5 text-slate-500">{time(packet.at)}</td>
                  <td className="whitespace-nowrap px-2 py-0.5 text-slate-400">{packet.interface}</td>
                  <td className="whitespace-nowrap px-2 py-0.5 text-slate-500">{packet.direction && t(`cap.${packet.direction}`)}</td>
                  <td className="w-full break-all px-2 py-0.5">{packet.summary}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {result && result.packets > result.listed.length && <p className="px-2 py-1 text-slate-500">{t("cap.more", { n: result.packets - result.listed.length })}</p>}
      </div>
      {id && <p className="shrink-0 text-xs text-amber-400">{t("cap.real_traffic_short")}</p>}
    </Frame>
  );
}

const CommandLineDone = ({ command }: { command: string }) => <code className="shrink-0 select-text break-all rounded-md bg-slate-950 px-3 py-2 text-xs text-slate-300">{command}</code>;
