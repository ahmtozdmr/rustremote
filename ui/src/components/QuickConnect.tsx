import { useState, type FormEvent, type ReactNode } from "react";
import type { Protocol, SerialLine, Target } from "../api";
import { brokenIp } from "../address";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { readQuick } from "../quickConnect";
import { comPort, DEFAULT_LINE, protocolTag } from "../serial";
import Movable from "./Movable";
import { BaudSelect, SerialPorts } from "./nodeFields";

interface Props {
  onClose: () => void;
  onConnect: (target: Extract<Target, { kind: "adhoc" }>, title: string) => void;
}

const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";
const PROTOCOLS: Protocol[] = ["ssh", "rdp", "vnc", "web", "serial"];

interface FormProps {
  /** Narrow (sidebar) layout. */
  stacked?: boolean;
  onConnect: Props["onConnect"];
  onCancel?: () => void;
}

function Labelled({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="block text-xs text-slate-400">{label}</span>
      {children}
    </label>
  );
}

export function QuickConnectForm({ stacked, onConnect, onCancel }: FormProps) {
  const [address, setAddress] = useState("");
  const [username, setUsername] = useState("");
  const [protocol, setProtocol] = useState<Protocol>("ssh");
  const [password, setPassword] = useState("");
  const [line, setLine] = useState<SerialLine>(DEFAULT_LINE);
  const [error, setError] = useState<string | null>(null);

  // "COM3" cannot be anything else, also with SSH still chosen.
  const serial = protocol === "serial" || comPort(address) !== null;

  function submit(e: FormEvent) {
    e.preventDefault();
    const port = protocol === "serial" ? address.trim() : comPort(address);
    if (port) {
      setError(null);
      setPassword("");
      onConnect({ kind: "adhoc", protocol: "serial", host: port, port: null, username: null, password: null, serial_line: line }, port);
      return;
    }
    const parsed = readQuick(address, username);
    if (!parsed) {
      setError(t("quick.bad_address"));
      return;
    }
    if (brokenIp(parsed.host)) {
      setError(t("error.bad_ip"));
      return;
    }
    setError(null);
    setPassword("");
    onConnect(
      {
        kind: "adhoc",
        protocol: parsed.protocol ?? protocol,
        host: parsed.host,
        port: parsed.port ?? null,
        username: parsed.user ?? null,
        password: password || null,
      },
      parsed.host.replace(/^https?:\/\//, ""),
    );
  }

  return (
    <form onSubmit={submit} className={stacked ? "space-y-2" : "space-y-3"}>
      <div className={stacked ? "space-y-2" : "flex gap-2"}>
        <div className={stacked ? "" : "w-28 shrink-0"}>
          <Labelled label={t("quick.protocol")}>
            <select className={input} value={serial ? "serial" : protocol} onChange={(e) => setProtocol(e.target.value as Protocol)}>
              {PROTOCOLS.map((p) => (
                <option key={p} value={p}>
                  {protocolTag(p)}
                </option>
              ))}
            </select>
          </Labelled>
        </div>
        <div className="min-w-0 flex-1">
          <Labelled label={serial ? t("editor.serial_port") : t("quick.host")}>
            <input
              className={input}
              autoFocus={!stacked}
              data-quick-host
              placeholder={serial ? "COM3" : t(protocol === "web" ? "quick.web_example" : "quick.host_example")}
              title={serial ? undefined : t("quick.host_hint")}
              value={address}
              onChange={(e) => setAddress(e.target.value)}
            />
          </Labelled>
        </div>
      </div>
      {serial ? (
        <>
          <SerialPorts value={address} onPick={setAddress} />
          <label className="flex items-center gap-2">
            <span className="shrink-0 text-slate-400">{t("serial.baud")}</span>
            <BaudSelect value={line.baud} onChange={(baud) => setLine({ ...line, baud })} />
          </label>
        </>
      ) : (
        <>
          <Labelled label={t("editor.username")}>
            <input className={input} data-quick-user autoComplete="off" placeholder={protocol === "rdp" ? t("quick.user_example") : undefined} value={username} onChange={(e) => setUsername(e.target.value)} />
          </Labelled>
          <Labelled label={t("quick.password")}>
            <input type="password" className={input} value={password} onChange={(e) => setPassword(e.target.value)} />
          </Labelled>
        </>
      )}
      {error && <p className="text-red-400">{error}</p>}
      <div className="flex justify-end gap-2">
        {onCancel && (
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onCancel}>
            {t("common.cancel")}
          </button>
        )}
        <button
          type="submit"
          disabled={!address.trim()}
          className={`rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white disabled:opacity-50 ${stacked ? "w-full" : ""}`}
        >
          {t("display.connect")}
        </button>
      </div>
    </form>
  );
}

export default function QuickConnect({ onClose, onConnect }: Props) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable onMouseDown={(e) => e.stopPropagation()} className="w-[32rem] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="font-semibold">⚡ {t("app.quick")}</h2>
        <QuickConnectForm
          onCancel={onClose}
          onConnect={(target, title) => {
            onConnect(target, title);
            onClose();
          }}
        />
      </Movable>
    </div>
  );
}
