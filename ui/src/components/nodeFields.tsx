// Controls shared by the editor of one node and the one for several hosts.
import { useCallback, useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, type Protocol, type RdpMode, type RdpResolution, type SerialLine, type SerialPort, type SshAgent, type SshAlgorithms, type SshAuth } from "../api";
import { COLOR_NAMES, tone } from "../colors";
import { Icon, ICON_GROUPS } from "../icons";
import { t } from "../i18n";
import { isKnownPage, PAGES } from "../management";
import { BAUDS } from "../serial";

export const input =
  "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500 disabled:opacity-50";

/** The Windows RDP control and mstsc.exe are offered on Windows, and shown where already chosen. */
export function rdpModes(nativeRdp: boolean, current: RdpMode): RdpMode[] {
  const all: RdpMode[] = ["embedded", "embedded_native", "external_mstsc"];
  return all.filter((mode) => mode === "embedded" || nativeRdp || mode === current);
}

export const PROTOCOLS: Protocol[] = ["ssh", "sftp", "rdp", "vnc", "web", "serial"];

export const LABELS: Record<string, string> = {
  ssh: "SSH", sftp: "SFTP", telnet: "editor.telnet", rdp: "RDP", vnc: "VNC", web: "Web", serial: "opt.serial",
  none: "opt.none", odd: "opt.odd", even: "opt.even", software: "XON/XOFF", hardware: "RTS/CTS",
  password: "opt.password", agent: "opt.agent", private_key: "opt.private_key",
  embedded: "opt.embedded", external_mstsc: "Windows mstsc.exe", embedded_native: "opt.embedded_native",
  general: "opt.ssh_general", allow_old: "opt.ssh_allow_old", modern_only: "opt.ssh_modern_only",
  auto: "opt.auto", on: "opt.on", off: "opt.off",
  fit_to_window: "res.fit", fullscreen: "res.fullscreen", fixed: "opt.fixed",
  embedded_web_view: "opt.embedded_web_view", external_chrome: "opt.external_chrome",
};

/** "Inherit | Own" switch at the right edge of every inheritable row. */
export function InheritSwitch({ label, inheriting, onChange }: { label: string; inheriting: boolean; onChange: (inherit: boolean) => void }) {
  const button = (inherit: boolean, text: string) => (
    <button
      type="button"
      aria-pressed={inheriting === inherit}
      onClick={() => inheriting !== inherit && onChange(inherit)}
      className={`px-2 py-0.5 ${
        inheriting !== inherit ? "text-slate-500 hover:text-slate-200" : inherit ? "bg-slate-700 text-slate-100" : "bg-sky-700 text-white"
      }`}
    >
      {text}
    </button>
  );
  return (
    <div role="group" aria-label={label} className="flex shrink-0 overflow-hidden rounded border border-slate-700 text-[11px] leading-4">
      {button(true, t("editor.inherit"))}
      {button(false, t("editor.own"))}
    </div>
  );
}

export function Select<T extends string>({ value, options, onChange }: { value: T; options: T[]; onChange: (v: T) => void }) {
  return (
    <select className={input} value={value} onChange={(e) => onChange(e.target.value as T)}>
      {options.map((o) => (
        <option key={o} value={o}>
          {t(LABELS[o] ?? o)}
        </option>
      ))}
    </select>
  );
}

export function SshAlgorithmsInput({ value, onChange }: { value: SshAlgorithms; onChange: (v: SshAlgorithms) => void }) {
  return (
    <>
      <Select<SshAlgorithms> value={value} options={["general", "allow_old", "modern_only"]} onChange={onChange} />
      <p className="mt-1 text-xs text-slate-500">{t("editor.ssh_algorithms_hint")}</p>
    </>
  );
}

export function Toggle({ value, onChange, text }: { value: boolean; onChange: (v: boolean) => void; text: string }) {
  return (
    <label className="flex items-center gap-2">
      <input type="checkbox" checked={value} onChange={(e) => onChange(e.target.checked)} />
      {text}
    </label>
  );
}

function authKind(a: SshAuth): "password" | "agent" | "private_key" {
  return typeof a === "string" ? a : "private_key";
}

function resKind(r: RdpResolution): "fit_to_window" | "fullscreen" | "fixed" {
  return typeof r === "string" ? r : "fixed";
}

const AGENT_NAMES: Record<SshAgent["kind"], string> = { openssh: "agent.openssh", pageant: "Pageant", socket: "opt.agent" };

/** What the agents of this computer offer, read when asked for. */
function AgentKeys() {
  const [agents, setAgents] = useState<SshAgent[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");

  async function read() {
    setBusy(true);
    setFailed("");
    try {
      setAgents(await api.sshAgentKeys());
    } catch (err) {
      setFailed(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-2 text-xs">
      <p className="text-slate-500">{t("agent.hint")}</p>
      <button type="button" className="rounded-md border border-slate-700 px-2 py-1 hover:bg-slate-800 disabled:opacity-50" disabled={busy} onClick={() => void read()}>
        {t(busy ? "common.wait" : "agent.show_keys")}
      </button>
      {failed && <p className="text-red-400">{failed}</p>}
      {agents?.map((agent) => (
        <div key={agent.kind} data-agent={agent.kind}>
          <p className="font-medium text-slate-300">
            {t(AGENT_NAMES[agent.kind])}: {agent.keys === null ? t("agent.not_running") : t("agent.count", { n: agent.keys.length })}
          </p>
          <ul>
            {agent.keys?.map((key, i) => (
              <li key={i} className="truncate text-slate-400" title={`${key.algorithm}\n${key.fingerprint}`}>
                {key.comment || key.fingerprint} <span className="text-slate-500">{key.algorithm}</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
      {agents?.every((agent) => !agent.keys?.length) && <p className="text-amber-400">{t("agent.how_to")}</p>}
    </div>
  );
}

export function SshAuthInput({ value, onChange }: { value: SshAuth; onChange: (v: SshAuth) => void }) {
  return (
    <div className="space-y-2">
      <Select
        value={authKind(value)}
        options={["password", "private_key", "agent"]}
        onChange={(k) => onChange(k === "private_key" ? { private_key: { path: "" } } : k)}
      />
      {typeof value === "object" && (
        <div className="flex gap-2">
          <input
            className={input}
            placeholder="C:\\Users\\...\\.ssh\\id_ed25519"
            value={value.private_key.path}
            onChange={(e) => onChange({ private_key: { path: e.target.value } })}
          />
          <button
            type="button"
            className="shrink-0 rounded-md px-2 hover:bg-slate-800"
            onClick={async () => {
              const picked = await open({ multiple: false, directory: false });
              if (typeof picked === "string") onChange({ private_key: { path: picked } });
            }}
          >
            {t("editor.pick")}
          </button>
        </div>
      )}
      {typeof value === "object" && (
        <p className="text-xs text-slate-500">{t("editor.key_passphrase")}</p>
      )}
      {value === "agent" && <AgentKeys />}
    </div>
  );
}

export function ResolutionInput({ value, onChange }: { value: RdpResolution; onChange: (v: RdpResolution) => void }) {
  return (
    <div className="flex gap-2">
      <Select
        value={resKind(value)}
        options={["fit_to_window", "fullscreen", "fixed"]}
        onChange={(k) => onChange(k === "fixed" ? { fixed: { width: 1920, height: 1080 } } : k)}
      />
      {typeof value === "object" && (
        <>
          <input className={`${input} w-24`} value={value.fixed.width} onChange={(e) => onChange({ fixed: { ...value.fixed, width: Number(e.target.value) || 0 } })} />
          <input className={`${input} w-24`} value={value.fixed.height} onChange={(e) => onChange({ fixed: { ...value.fixed, height: Number(e.target.value) || 0 } })} />
        </>
      )}
    </div>
  );
}

/** Speed of a serial line; one from elsewhere stays in the list. */
export function BaudSelect({ value, onChange }: { value: number; onChange: (v: number) => void }) {
  const speeds = BAUDS.includes(value) ? BAUDS : [...BAUDS, value].sort((a, b) => a - b);
  return (
    <select className={input} aria-label={t("serial.baud")} title={t("serial.baud")} value={value} onChange={(e) => onChange(Number(e.target.value))}>
      {speeds.map((baud) => (
        <option key={baud} value={baud}>{baud}</option>
      ))}
    </select>
  );
}

export function SerialLineInput({ value, onChange }: { value: SerialLine; onChange: (v: SerialLine) => void }) {
  const number = (label: string, key: "data_bits" | "stop_bits", options: number[]) => (
    <label className="block space-y-1">
      <span className="text-xs text-slate-500">{label}</span>
      <select className={input} value={value[key]} onChange={(e) => onChange({ ...value, [key]: Number(e.target.value) })}>
        {options.map((n) => (
          <option key={n} value={n}>{n}</option>
        ))}
      </select>
    </label>
  );
  return (
    <div className="space-y-2">
      <label className="block space-y-1">
        <span className="text-xs text-slate-500">{t("serial.baud")}</span>
        <BaudSelect value={value.baud} onChange={(baud) => onChange({ ...value, baud })} />
      </label>
      <div className="grid grid-cols-2 gap-2">
        {number(t("serial.data_bits"), "data_bits", [5, 6, 7, 8])}
        {number(t("serial.stop_bits"), "stop_bits", [1, 2])}
        <label className="block space-y-1">
          <span className="text-xs text-slate-500">{t("serial.parity")}</span>
          <Select value={value.parity} options={["none", "even", "odd"]} onChange={(parity) => onChange({ ...value, parity })} />
        </label>
        <label className="block space-y-1">
          <span className="text-xs text-slate-500">{t("serial.flow")}</span>
          <Select value={value.flow} options={["none", "software", "hardware"]} onChange={(flow) => onChange({ ...value, flow })} />
        </label>
      </div>
    </div>
  );
}

/** The ports plugged in right now; a click takes one. */
export function SerialPorts({ value, onPick }: { value: string; onPick: (name: string) => void }) {
  const [ports, setPorts] = useState<SerialPort[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(() => {
    setError(null);
    api.serialPorts().then(setPorts, (err) => setError(errorText(err)));
  }, []);
  useEffect(load, [load]);
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-xs text-slate-500">
      <span>{error ?? (ports === null ? "…" : t(ports.length > 0 ? "serial.ports" : "serial.no_ports"))}</span>
      {ports?.map((port) => (
        <button
          key={port.name}
          type="button"
          aria-pressed={port.name === value.trim()}
          className={`max-w-full truncate rounded border px-1.5 py-0.5 ${port.name === value.trim() ? "border-sky-600 text-sky-300" : "border-slate-700 text-slate-300 hover:border-slate-500"}`}
          title={port.description ?? port.name}
          onClick={() => onPick(port.name)}
        >
          {port.name}
          {port.description && <span className="text-slate-500"> {port.description}</span>}
        </button>
      ))}
      <button type="button" className="rounded px-1 hover:bg-slate-800 hover:text-slate-200" title={t("serial.refresh")} aria-label={t("serial.refresh")} onClick={load}>
        ↻
      </button>
    </div>
  );
}

/** Management page of an SSH host: a known product or an address. `none`: may be left empty. */
export function ManagementInput({ value, onChange, none = false }: { value: string | null; onChange: (v: string | null) => void; none?: boolean }) {
  const custom = value !== null && !isKnownPage(value);
  return (
    <div className="space-y-1">
      <select className={input} aria-label={t("management.menu")} value={custom ? "custom" : (value ?? "")} onChange={(e) => onChange(e.target.value === "custom" ? "" : e.target.value || null)}>
        {none && <option value="">{t("management.none")}</option>}
        {PAGES.map((page) => (
          <option key={page.id} value={page.id}>
            {`${page.label} (${page.at})`}
          </option>
        ))}
        <option value="custom">{t("management.custom")}</option>
      </select>
      {custom && (
        <>
          <input className={input} aria-label={t("management.address")} placeholder=":8443/admin" spellCheck={false} value={value} onChange={(e) => onChange(e.target.value)} />
          <p className="text-xs text-slate-500">
            {t("management.address_hint")} {t("management.other_login")}
          </p>
        </>
      )}
    </div>
  );
}

/** Colour marks to choose from; `null` = no colour. */
export function ColorPicker({ value, onChange }: { value: string | null; onChange: (name: string | null) => void }) {
  const swatch = (name: string | null) => {
    const label = t(name ? `color.${name}` : "color.none");
    return (
      <button
        key={label}
        type="button"
        title={label}
        aria-label={label}
        aria-pressed={value === name}
        onClick={() => onChange(name)}
        className={`flex h-6 w-6 items-center justify-center rounded-full border-2 ${value === name ? "border-slate-100" : "border-transparent hover:border-slate-600"}`}
      >
        <Swatch color={name} />
      </button>
    );
  };
  return <div className="flex flex-wrap gap-0.5">{[null, ...COLOR_NAMES].map(swatch)}</div>;
}

/** Round sample of a colour; crossed out for "no colour". */
export function Swatch({ color }: { color: string | null }) {
  const fill = tone(color);
  return fill ? (
    <span className="h-3.5 w-3.5 shrink-0 rounded-full" style={{ backgroundColor: fill }} />
  ) : (
    <svg width="14" height="14" viewBox="0 0 14 14" className="shrink-0 text-slate-500" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <circle cx="7" cy="7" r="6" />
      <path d="M2.8 11.2 11.2 2.8" />
    </svg>
  );
}

/** Icons to choose from; `null` = the protocol's icon. */
export function IconPicker({ value, onChange }: { value: string | null; onChange: (name: string | null) => void }) {
  return (
    <div className="space-y-1.5 rounded border border-slate-800 bg-slate-900 p-2">
      <button
        type="button"
        className={`rounded px-2 py-0.5 text-[11px] ${value === null ? "bg-sky-800 text-white" : "text-slate-400 hover:bg-slate-800"}`}
        onClick={() => onChange(null)}
      >
        {t("editor.default_icon")}
      </button>
      {ICON_GROUPS.map((g) => (
        <div key={g.labelKey}>
          <p className="text-[10px] text-slate-500">{t(g.labelKey)}</p>
          <div className="flex flex-wrap gap-1">
            {g.names.map((n) => (
              <button
                key={n}
                type="button"
                title={n}
                onClick={() => onChange(n)}
                className={`rounded p-1 ${value === n ? "bg-sky-800 text-white" : "text-slate-300 hover:bg-slate-800"}`}
              >
                <Icon name={n} size={18} />
              </button>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
