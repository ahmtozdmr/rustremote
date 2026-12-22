import { useState, type FormEvent } from "react";
import type { Protocol, Target } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";

interface Props {
  onClose: () => void;
  onConnect: (target: Extract<Target, { kind: "adhoc" }>, title: string) => void;
}

const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";
const PROTOCOLS: Protocol[] = ["ssh", "rdp", "vnc", "web"];

/** Parse `proto://user@host:port` (every part but host optional). */
export function parseQuick(raw: string): { protocol?: Protocol; user?: string; host: string; port?: number } | null {
  const m = /^(?:(ssh|sftp|rdp|vnc|https?):\/\/)?(?:([^@/\s]+)@)?([^:/\s]+|\[[^\]]+\])(?::(\d{1,5}))?(\/.*)?$/i.exec(
    raw.trim(),
  );
  if (!m) return null;
  const scheme = m[1]?.toLowerCase();
  const protocol = (scheme === "http" || scheme === "https" ? "web" : scheme) as Protocol | undefined;
  return { protocol, user: m[2], host: scheme?.startsWith("http") ? raw.trim() : m[3], port: m[4] ? Number(m[4]) : undefined };
}

interface FormProps {
  /** Narrow (sidebar) layout. */
  stacked?: boolean;
  onConnect: Props["onConnect"];
  onCancel?: () => void;
}

export function QuickConnectForm({ stacked, onConnect, onCancel }: FormProps) {
  const [address, setAddress] = useState("");
  const [protocol, setProtocol] = useState<Protocol>("ssh");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);

  function submit(e: FormEvent) {
    e.preventDefault();
    const parsed = parseQuick(address);
    if (!parsed) {
      setError(t("quick.bad_address"));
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
        <select
          className={stacked ? input : `${input} w-28`}
          aria-label={t("quick.protocol")}
          value={protocol}
          onChange={(e) => setProtocol(e.target.value as Protocol)}
        >
          {PROTOCOLS.map((p) => (
            <option key={p} value={p}>
              {p.toUpperCase()}
            </option>
          ))}
        </select>
        <input
          className={input}
          autoFocus={!stacked}
          aria-label={t("quick.address")}
          placeholder={stacked ? t("quick.address") : t("quick.address_hint")}
          title={t("quick.address_hint")}
          value={address}
          onChange={(e) => setAddress(e.target.value)}
        />
      </div>
      <input
        type="password"
        className={input}
        aria-label={t("quick.password")}
        placeholder={t("quick.password")}
        value={password}
        onChange={(e) => setPassword(e.target.value)}
      />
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
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onClick={onClose}>
      <div onClick={(e) => e.stopPropagation()} className="w-[32rem] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="font-semibold">⚡ {t("app.quick")}</h2>
        <QuickConnectForm
          onCancel={onClose}
          onConnect={(target, title) => {
            onConnect(target, title);
            onClose();
          }}
        />
      </div>
    </div>
  );
}
