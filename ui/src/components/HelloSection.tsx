import { useEffect, useState } from "react";
import { api, errorText, type HelloLevel, type HelloSupport, type VaultStatus } from "../api";
import { helloReason } from "../hello";
import { t, useLang } from "../i18n";
import { input } from "./settingsForm";

const LEVELS: HelloLevel[] = ["lock", "start"];

/** Settings > Security: open the vault with Windows Hello. Nothing on other systems. */
export default function HelloSection({ onVault }: { onVault: (status: VaultStatus) => void }) {
  useLang();
  const [support, setSupport] = useState<HelloSupport | null>(null);
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [level, setLevel] = useState<HelloLevel>("lock");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);

  function show(st: VaultStatus) {
    setStatus(st);
    if (st.helloLevel) setLevel(st.helloLevel);
  }

  useEffect(() => {
    api
      .helloSupport()
      .then(setSupport)
      .catch(() => undefined);
    api
      .vaultStatus()
      .then(show)
      .catch(() => undefined);
  }, []);

  if (!support?.windows || !status) return null;

  const on = status.hello !== "off" && status.hello !== "broken";
  const changed = on && level !== status.helloLevel;
  const reason = helloReason(status.hello);

  async function run(action: () => Promise<VaultStatus>, done: string) {
    setBusy(true);
    setMsg(null);
    try {
      const st = await action();
      setPassword("");
      show(st);
      onVault(st);
      setMsg({ ok: true, text: t(done) });
    } catch (err) {
      const code = (err as { code?: string }).code;
      setMsg({ ok: false, text: code === "wrong_password" ? t("settings.pw.wrong") : code === "cancelled" ? t("hello.cancelled") : errorText(err) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <h3 className="mt-5 mb-1 font-semibold">{t("hello.title")}</h3>
      <p className="mb-2 max-w-md text-xs text-slate-500">{t("hello.info")}</p>
      <p className="mb-2 max-w-md text-xs text-amber-400">{t("hello.pin_warning")}</p>
      {status.passwordless ? (
        <p className="max-w-md text-xs text-slate-400">{t("hello.needs_password")}</p>
      ) : !support.available && !on ? (
        <p className="max-w-md text-xs text-slate-400">{t("error.hello_unavailable")}</p>
      ) : (
        <div className="flex max-w-md flex-col gap-2">
          <p className="text-xs">
            {t("settings.recovery.status")}{" "}
            <span className={on ? "text-emerald-400" : "text-slate-400"}>{t(on ? "hello.on" : "hello.off")}</span>
          </p>
          {status.hello === "broken" && reason && <p className="text-xs text-amber-400">{t(reason)}</p>}
          {LEVELS.map((id) => (
            <label key={id} className="flex items-start gap-2">
              <input
                type="radio"
                name="hello-level"
                className="mt-1 accent-sky-500 disabled:opacity-40"
                checked={level === id}
                disabled={busy || (id === "start" && !support.tpm)}
                onChange={() => setLevel(id)}
              />
              <span>
                <span className="block">{t(`hello.level.${id}`)}</span>
                <span className="block text-xs text-slate-500">{t(id === "start" && !support.tpm ? "error.hello_no_tpm" : `hello.level.${id}.hint`)}</span>
              </span>
            </label>
          ))}
          {(!on || changed) && (
            <>
              <input className={input} type="password" autoComplete="off" placeholder={t("settings.pw.current")} value={password} onChange={(e) => setPassword(e.target.value)} />
              <button
                type="button"
                className="self-start rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
                disabled={busy || !password}
                onClick={() => void run(() => (on ? api.helloLevel(password, level) : api.helloEnable(password, level)), on ? "hello.level_changed" : "hello.enabled")}
              >
                {busy ? t("common.wait") : t(on ? "hello.change_level" : "hello.enable")}
              </button>
              {busy && !on && <p className="text-xs text-slate-400">{t("hello.asks_twice")}</p>}
            </>
          )}
          {status.hello !== "off" && (
            <button
              type="button"
              className="self-start rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50"
              disabled={busy}
              onClick={() => void run(() => api.helloDisable(), "hello.disabled")}
            >
              {t("hello.disable")}
            </button>
          )}
          {on && !status.recovery && <p className="text-xs text-amber-400">{t("hello.no_recovery")}</p>}
          {msg && <p className={msg.ok ? "text-emerald-400" : "text-red-400"}>{msg.text}</p>}
        </div>
      )}
    </>
  );
}
