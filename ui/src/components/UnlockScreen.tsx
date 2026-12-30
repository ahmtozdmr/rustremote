import { useEffect, useRef, useState, type FormEvent } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorText, type VaultStatus } from "../api";
import { asksAtStart, asksOnReturn, helloReason, returnAfterLock } from "../hello";
import { LOCK_KEY } from "../lockState";
import { splashGone } from "../splash";
import Logo from "./Logo";
import VaultChanges from "./VaultChanges";
import { detectLang, LOCALES, localeTitle, setLang, t, useLang } from "../i18n";

interface Props {
  status: VaultStatus;
  /** Saved UI language; `null` on first run (a selector is shown). */
  language: string | null;
  /** Persist the language chosen on this screen. */
  onLanguage: (lang: string) => Promise<void>;
  onUnlocked: (status: VaultStatus) => void | Promise<void>;
  /** Something else than the lock changed. */
  onStatus: (status: VaultStatus) => void;
  /** The settings are loaded, and the vault has not been open since the app was started. */
  justStarted: boolean;
  /** The vault has been open since the app was started. */
  lockedAgain: boolean;
  /** Sessions go on behind this screen. */
  keepSessions: boolean;
}

type Mode = "unlock" | "forgot" | "recover" | "reset";

const field = "w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-2 outline-none focus:border-sky-500";
const primary = "w-full rounded-md bg-sky-600 py-2 font-medium text-white hover:bg-sky-500 disabled:opacity-50";
const link = "text-xs text-slate-400 underline-offset-2 hover:text-sky-400 hover:underline";

export default function UnlockScreen({ status, language, onLanguage, onUnlocked: done, onStatus, justStarted, lockedAgain, keepSessions }: Props) {
  useLang();
  const creating = !status.initialized;
  const [lang, setLangChoice] = useState(() => language ?? detectLang());
  // First run: the chosen language is saved once the vault opens.
  const onUnlocked = async (next: VaultStatus) => {
    if (language === null) await onLanguage(lang);
    await done(next);
  };
  const [mode, setMode] = useState<Mode>("unlock");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [code, setCode] = useState("");
  const [resetText, setResetText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  function go(next: Mode) {
    setMode(next);
    setError(null);
    setPassword("");
    setConfirm("");
    setCode("");
    setResetText("");
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (err) {
      const c = (err as { code?: string }).code;
      setError(c === "wrong_password" && mode === "recover" ? t("unlock.recovery_wrong") : errorText(err));
    } finally {
      setBusy(false);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if ((creating || mode === "recover") && password !== confirm) {
      setError(t("unlock.mismatch"));
      return;
    }
    void run(async () => {
      if (mode === "recover") {
        const next = await api.vaultRecover(code, password);
        go("unlock");
        await onUnlocked(next);
        return;
      }
      if (mode === "reset") {
        const sure = await ask(t("unlock.reset_confirm"), {
          title: t("unlock.reset_title"),
          kind: "warning",
          okLabel: t("unlock.reset_ok"),
          cancelLabel: t("common.cancel"),
        });
        if (!sure) return;
        const out = await api.vaultReset(resetText);
        go("unlock");
        setNotice(t("unlock.reset_done", { path: out.backup }));
        await onUnlocked(out.status);
        return;
      }
      const next = creating ? await api.vaultCreate(password) : await api.vaultUnlock(password);
      setPassword("");
      setConfirm("");
      await onUnlocked(next);
    });
  }

  const [helloAsks, setHelloAsks] = useState(false);
  /** Hello was asked since the lock, or the password is being typed: it does not come up by itself any more. */
  const helloDone = useRef(false);
  /** Resolves with `false` when another window is in front and nobody was asked. */
  async function askHello(): Promise<boolean> {
    helloDone.current = true;
    setHelloAsks(true);
    setError(null);
    try {
      await onUnlocked(await api.helloUnlock());
    } catch (err) {
      const c = (err as { code?: string }).code;
      if (c === "hello_background") return false;
      // The reason of a broken record stays on the screen with the new status.
      if (c !== "cancelled" && c !== "hello_broken") setError(errorText(err));
      await api.vaultStatus().then(onStatus, () => undefined);
    } finally {
      setHelloAsks(false);
    }
    return true;
  }

  useEffect(() => {
    if (!asksAtStart(status, justStarted)) return;
    let live = true;
    let stop: (() => void) | undefined;
    void splashGone.then(async () => {
      if (!live || (await askHello()) || !live) return;
      // Once, when the person comes back to this window.
      const unlisten = await getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (!focused || !live) return;
        unlisten();
        void askHello();
      });
      stop = unlisten;
      if (!live) unlisten();
    });
    return () => {
      live = false;
      stop?.();
    };
    // Once: when the settings are there, or the default language would be saved over the chosen one.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [justStarted]);

  // Locked again: Hello asks once, when the person is back.
  const onReturn = asksOnReturn(status, lockedAgain);
  useEffect(() => {
    if (!onReturn) return;
    const back = returnAfterLock(Date.now());
    let live = true;
    let stop: (() => void) | undefined;
    const come = () => {
      if (live && !helloDone.current) void askHello().then((asked) => void (helloDone.current = asked));
    };
    const move = (e: PointerEvent) => back.moved(Date.now(), e.screenX, e.screenY) && come();
    const pressed = (key: string) => {
      if (key === "Enter") return void (back.enter(Date.now()) && come());
      // The password is being typed.
      if (key.length === 1) helloDone.current = true;
    };
    const key = (e: KeyboardEvent) => pressed(e.key);
    const lockKey = (e: Event) => pressed((e as CustomEvent<string>).detail);
    window.addEventListener("pointermove", move);
    window.addEventListener("keydown", key);
    window.addEventListener(LOCK_KEY, lockKey);
    void getCurrentWindow()
      .onFocusChanged(({ payload: focused }) => focused && come())
      .then((unlisten) => (live ? (stop = unlisten) : unlisten()), () => undefined);
    return () => {
      live = false;
      stop?.();
      window.removeEventListener("pointermove", move);
      window.removeEventListener("keydown", key);
      window.removeEventListener(LOCK_KEY, lockKey);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onReturn]);
  const reason = helloReason(status.hello);

  const [version, setVersion] = useState("");
  useEffect(() => {
    api
      .appInfo()
      .then((i) => setVersion(i.version))
      .catch(() => undefined);
  }, []);

  const title =
    mode === "forgot" ? t("unlock.forgot") : mode === "recover" ? t("unlock.recover_title") : mode === "reset" ? t("unlock.reset_title") : null;

  if (status.changes)
    return (
      <VaultChanges
        changes={status.changes}
        busy={busy}
        error={error}
        onAccept={() => void run(async () => onUnlocked(await api.vaultAcceptChanges()))}
        onLock={() => void run(async () => onStatus(await api.vaultLock(keepSessions)))}
      />
    );

  return (
    <div className="flex h-full items-center justify-center">
      <form onSubmit={submit} className="w-[26rem] space-y-4 rounded-xl border border-slate-800 bg-slate-900 p-8 shadow-xl">
        <div className="flex items-center gap-3">
          <Logo size={44} />
          <h1 className="text-xl font-semibold text-sky-400">RustRemote</h1>
          {version && <span className="ml-auto text-xs text-slate-500">v{version}</span>}
        </div>
        {language === null && mode === "unlock" && (
          <div className="flex items-center gap-2 text-sm">
            <span className="text-slate-400">{t("unlock.language")}</span>
            <select
              className="rounded-md border border-slate-700 bg-slate-950 px-2 py-1 outline-none focus:border-sky-500"
              value={lang}
              onChange={(e) => {
                setLangChoice(e.target.value);
                void setLang(e.target.value);
              }}
            >
              {Object.entries(LOCALES).map(([code, l]) => (
                <option key={code} value={code}>
                  {localeTitle(l)}
                </option>
              ))}
            </select>
          </div>
        )}
        {title && <h2 className="text-sm font-semibold text-slate-200">{title}</h2>}
        {notice && <p className="text-xs text-emerald-400">{notice}</p>}

        {mode === "unlock" && status.passwordless && !creating && (
          <>
            <p className="text-sm text-slate-400">{t("unlock.passwordless")}</p>
            {error && <p className="text-sm text-red-400">{error}</p>}
            <button
              type="button"
              autoFocus
              disabled={busy}
              className={primary}
              onClick={() => void run(async () => onUnlocked(await api.vaultUnlockPasswordless()))}
            >
              {busy ? t("common.wait") : t("unlock.open")}
            </button>
          </>
        )}

        {mode === "unlock" && !(status.passwordless && !creating) && (
          <>
            <p className="text-sm text-slate-400">
              {creating ? t("unlock.create_intro") : t("unlock.intro")}
              {keepSessions && ` ${t("unlock.sessions_go_on")}`}
            </p>
            <input type="password" autoFocus className={field} placeholder={t("unlock.password")} value={password} onChange={(e) => setPassword(e.target.value)} />
            {creating && (
              <input type="password" className={field} placeholder={t("unlock.password_again")} value={confirm} onChange={(e) => setConfirm(e.target.value)} />
            )}
            {error && <p className="text-sm text-red-400">{error}</p>}
            {!creating && reason && <p className="text-xs text-amber-400">{t(reason)}</p>}
            <button type="submit" disabled={busy || password.length === 0} className={primary}>
              {busy ? t("common.wait") : creating ? t("unlock.create") : t("unlock.unlock")}
            </button>
            {!creating && status.hello === "ready" && (
              <button
                type="button"
                disabled={busy || helloAsks}
                className="w-full rounded-md border border-slate-700 py-2 text-sm text-slate-300 hover:bg-slate-800 disabled:opacity-50"
                onClick={() => void askHello()}
              >
                {helloAsks ? t("hello.waiting") : t("hello.unlock")}
              </button>
            )}
            {creating && (
              <div className="space-y-1 border-t border-slate-800 pt-3 text-center">
                <button
                  type="button"
                  disabled={busy}
                  className="w-full rounded-md border border-slate-700 py-2 text-sm text-slate-300 hover:bg-slate-800 disabled:opacity-50"
                  onClick={() => void run(async () => onUnlocked(await api.vaultCreatePasswordless()))}
                >
                  {t("unlock.no_password")}
                </button>
                <p className="text-balance text-xs text-amber-400">{t("unlock.no_password_warning")}</p>
                <p className="text-xs text-slate-500">{t("unlock.no_password_hint")}</p>
              </div>
            )}
            {!creating && (
              <div className="text-center">
                <button type="button" className={link} onClick={() => go("forgot")}>
                  {t("unlock.forgot_link")}
                </button>
              </div>
            )}
          </>
        )}

        {mode === "forgot" && (
          <>
            <p className="text-sm text-slate-400">
              {t("unlock.forgot_info")}
            </p>
            <button type="button" className={primary} disabled={!status.recovery} onClick={() => go("recover")}>
              {t("unlock.recover_option")}
            </button>
            {!status.recovery && <p className="text-xs text-slate-500">{t("unlock.no_recovery")}</p>}
            <button type="button" className="w-full rounded-md border border-red-800 py-2 text-red-300 hover:bg-red-950" onClick={() => go("reset")}>
              {t("unlock.reset_option")}
            </button>
            <div className="text-center">
              <button type="button" className={link} onClick={() => go("unlock")}>
                {t("common.back")}
              </button>
            </div>
          </>
        )}

        {mode === "recover" && (
          <>
            <input
              autoFocus
              className={`${field} font-mono uppercase`}
              placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
              value={code}
              onChange={(e) => setCode(e.target.value)}
              autoComplete="off"
              spellCheck={false}
            />
            <input type="password" className={field} placeholder={t("unlock.new_password")} value={password} onChange={(e) => setPassword(e.target.value)} />
            <input type="password" className={field} placeholder={t("unlock.new_password_again")} value={confirm} onChange={(e) => setConfirm(e.target.value)} />
            {error && <p className="text-sm text-red-400">{error}</p>}
            <button type="submit" disabled={busy || code.replace(/[^0-9a-z]/gi, "").length < 24 || password.length < 8} className={primary}>
              {busy ? t("common.wait") : t("unlock.recover_submit")}
            </button>
            <div className="text-center">
              <button type="button" className={link} onClick={() => go("forgot")}>
                {t("common.back")}
              </button>
            </div>
          </>
        )}

        {mode === "reset" && (
          <>
            <p className="text-sm text-slate-400">
              {t("unlock.reset_info")}
              {keepSessions && ` ${t("unlock.reset_sessions")}`}
            </p>
            <p className="text-sm text-slate-300">
              {t("unlock.reset_type", { word: "SIFIRLA" })}
            </p>
            <input autoFocus className={`${field} font-mono`} value={resetText} onChange={(e) => setResetText(e.target.value)} autoComplete="off" />
            {error && <p className="text-sm text-red-400">{error}</p>}
            <button
              type="submit"
              disabled={busy || resetText.trim() !== "SIFIRLA"}
              className="w-full rounded-md bg-red-700 py-2 font-medium text-white hover:bg-red-600 disabled:opacity-50"
            >
              {busy ? t("common.wait") : t("unlock.reset_submit")}
            </button>
            <div className="text-center">
              <button type="button" className={link} onClick={() => go("forgot")}>
                {t("common.cancel")}
              </button>
            </div>
          </>
        )}
      </form>
    </div>
  );
}
