import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { api, errorText, isAppError, type AppError, type VirtualInventory, type VirtualLoginChoice, type VirtualLogins, type VirtualProgress, type VirtualRequest, type VirtualSource } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { isProxmox, sourceAt, SOURCES, withoutPort } from "../virtualImport";
import { input } from "./settingsForm";

interface Props {
  /** The chosen system; the port of the address can make it a Datacenter Manager. */
  source: VirtualSource;
  /** Address to start with. */
  address: string;
  /** It is one cluster of a Datacenter Manager. */
  cluster?: boolean;
  fetch: (request: VirtualRequest, onProgress: (p: VirtualProgress) => void, signal: AbortSignal) => Promise<VirtualInventory>;
  onRead: (inventory: VirtualInventory, source: VirtualSource) => void;
  onClose: () => void;
  /** Shown above the address; locked while a read is running. */
  children?: ReactNode;
}

/** Value of the login list for typing another login. */
const TYPED = "typed";
export const primary = "rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50";
export const plain = "rounded-md px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50";

/** Address and login of a server whose machines are imported, up to the finished read. */
export default function VirtualServer({ source: chosen, address: start, cluster = false, fetch, onRead, onClose, children }: Props) {
  const [address, setAddress] = useState(start);
  const system = (text: string) => (cluster ? chosen : sourceAt(chosen, text));
  const source = system(address);
  const [known, setKnown] = useState<VirtualLogins | null>(null);
  const [choice, setChoice] = useState(TYPED);
  const [username, setUsername] = useState("");
  const [secret, setSecret] = useState("");
  const [save, setSave] = useState(false);
  const [progress, setProgress] = useState<VirtualProgress | null>(null);
  const [certificate, setCertificate] = useState<AppError | null>(null);
  const [error, setError] = useState<string | null>(null);
  const reading = useRef<AbortController | null>(null);
  useEffect(() => () => reading.current?.abort(), []);

  function close() {
    if (reading.current) reading.current.abort();
    else onClose();
  }
  useLayer(ESC.dialog, close);

  // The newest answer wins when the address is changed quickly.
  const asked = useRef(0);
  async function lookUp(text: string) {
    const id = ++asked.current;
    if (!text.trim()) return setKnown(null);
    try {
      const next = await api.virtualLogins(system(text), text);
      if (id !== asked.current) return;
      setKnown(next);
      setChoice(next.logins.length ? "0" : TYPED);
      setError(null);
    } catch (err) {
      if (id === asked.current) setError(errorText(err));
    }
  }
  // Another system has other logins for the same address.
  useEffect(() => {
    setCertificate(null);
    setError(null);
    setKnown(null);
    setChoice(TYPED);
    void lookUp(address);
  }, [chosen]);

  function login(): VirtualLoginChoice {
    const found = choice === TYPED ? null : known?.logins[Number(choice)];
    if (!found) return { kind: "typed", username, secret, save: save && !!known?.protected };
    return found.id ? { kind: "device", id: found.id } : { kind: "host" };
  }

  async function read(trust: string | null) {
    const stop = new AbortController();
    reading.current = stop;
    setError(null);
    setCertificate(null);
    setProgress({ done: 0, total: 0 });
    try {
      onRead(await fetch({ source, address, login: login(), trust }, setProgress, stop.signal), source);
    } catch (err) {
      if (isAppError(err) && (err.code === "certificate_unknown" || err.code === "certificate_changed")) setCertificate(err);
      else if (!stop.signal.aborted) {
        const other = !cluster && source === "proxmox" && withoutPort(address) && isAppError(err) && err.code === "virtual_unreachable";
        setError(other ? `${errorText(err)}\n${t("virtual.other_port")}` : errorText(err));
      }
    } finally {
      reading.current = null;
      setProgress(null);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!progress) void read(null);
  }

  const typed = choice === TYPED;
  const changed = certificate?.code === "certificate_changed";
  return (
    <form onSubmit={submit} className="space-y-3">
      <fieldset disabled={!!progress} className="space-y-3">
        {children}
        <label className="block space-y-1">
          <span className="text-xs text-slate-400">{t(cluster ? "virtual.address.cluster" : `virtual.address.${source}`)}</span>
          <input
            autoFocus={!start}
            autoComplete="off"
            spellCheck={false}
            className={input}
            placeholder="192.168.1.10"
            value={address}
            onChange={(e) => {
              setAddress(e.target.value);
              setCertificate(null);
              // A stored login belongs to the address it was offered for.
              setKnown(null);
              setChoice(TYPED);
            }}
            onBlur={() => !known && void lookUp(address)}
          />
        </label>
        {known && known.logins.length > 0 && (
          <label className="block space-y-1">
            <span className="text-xs text-slate-400">{t("virtual.login")}</span>
            <select className={input} value={choice} onChange={(e) => setChoice(e.target.value)}>
              {known.logins.map((item, i) => (
                <option key={item.id ?? "host"} value={i}>
                  {`${item.username} (${t(item.token ? "virtual.login_token" : item.id ? "virtual.login_device" : "virtual.login_host")})`}
                </option>
              ))}
              <option value={TYPED}>{t("virtual.login_other")}</option>
            </select>
          </label>
        )}
        {typed && (
          <>
            <div className="flex gap-2">
              <label className="block min-w-0 flex-1 space-y-1">
                <span className="text-xs text-slate-400">{t(isProxmox(source) ? "virtual.username" : "virtual.user")}</span>
                <input autoComplete="off" spellCheck={false} className={input} placeholder={SOURCES.find((item) => item.id === source)?.user} value={username} onChange={(e) => setUsername(e.target.value)} />
              </label>
              <label className="block min-w-0 flex-1 space-y-1">
                <span className="text-xs text-slate-400">{t(isProxmox(source) ? "virtual.secret" : "virtual.password")}</span>
                <input type="password" autoComplete="off" className={input} value={secret} onChange={(e) => setSecret(e.target.value)} />
              </label>
            </div>
            {known?.protected && (
              <label className="flex items-center gap-2 text-xs">
                <input type="checkbox" checked={save} onChange={(e) => setSave(e.target.checked)} />
                {t("virtual.save")}
              </label>
            )}
            <p className="text-xs text-slate-500">{t(`virtual.hint.${source}`)}</p>
          </>
        )}
      </fieldset>
      {certificate && (
        <div className={`space-y-2 rounded-md border p-3 text-xs ${changed ? "border-red-700 bg-red-950/40 text-red-200" : "border-amber-700 bg-amber-950/30 text-amber-200"}`}>
          <p>{t(changed ? "virtual.cert_changed" : isProxmox(source) ? "virtual.cert_new" : "virtual.cert_new_other", { addr: `${certificate.host}:${certificate.port}` })}</p>
          <p className="select-text break-all font-mono">{certificate.fingerprint}</p>
          <button type="button" className={`rounded-md border px-3 py-1 ${changed ? "border-red-700 hover:bg-red-900/50" : "border-amber-700 hover:bg-amber-900/40"}`} onClick={() => void read(certificate.fingerprint ?? null)}>
            {t("virtual.cert_trust")}
          </button>
        </div>
      )}
      {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
      {progress && <p className="text-xs text-slate-400">{t(progress.total ? "virtual.reading_n" : "virtual.reading", progress)}</p>}
      <div className="flex justify-end gap-2">
        <button type="button" className={plain} onClick={close}>
          {t("common.cancel")}
        </button>
        <button type="submit" disabled={!!progress || !address.trim() || (typed && (!username.trim() || !secret))} className={primary}>
          {t("virtual.read")}
        </button>
      </div>
    </form>
  );
}
