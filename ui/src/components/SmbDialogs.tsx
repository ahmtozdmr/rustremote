import { useRef, useState, type FormEvent, type ReactNode } from "react";
import { errorText, type SmbCredentials } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { isShareName } from "../shareName";
import Movable from "./Movable";
import CopyButton from "./CopyButton";

const LAST_SHARE = "rustremote.smb.share";
const field = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";
const primary = "w-full rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50";

function Dialog({ title, detail, onClose, children }: { title: string; detail: string; onClose: () => void; children: ReactNode }) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable role="dialog" aria-label={title} onMouseDown={(e) => e.stopPropagation()} className="w-88 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="mb-3 flex items-start gap-2">
          <h2 className="min-w-0 flex-1 font-semibold">
            {title}
            <span className="block truncate text-xs font-normal text-slate-500">{detail}</span>
          </h2>
          <button type="button" className="rounded px-1.5 text-slate-400 hover:bg-slate-800" title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        </div>
        {children}
      </Movable>
    </div>
  );
}

/** Asks for the name of a share; offers the last one again. */
export function SmbShareDialog({ title, onOpen, onClose }: { title: string; onOpen: (share: string) => void; onClose: () => void }) {
  const [share, setShare] = useState(() => localStorage.getItem(LAST_SHARE) ?? "");
  const name = share.trim();
  const valid = isShareName(name);

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!valid) return;
    localStorage.setItem(LAST_SHARE, name);
    onClose();
    onOpen(name);
  }

  return (
    <Dialog title={t("smb.custom_title")} detail={title} onClose={onClose}>
      <form onSubmit={submit} className="space-y-3">
        <input
          autoFocus
          autoComplete="off"
          spellCheck={false}
          aria-label={t("smb.share_name")}
          placeholder={t("smb.share_placeholder")}
          className={field}
          value={share}
          onFocus={(e) => e.target.select()}
          onChange={(e) => setShare(e.target.value)}
        />
        {name && !valid && <p className="text-xs text-red-400">{t("error.smb_bad_share")}</p>}
        <button type="submit" disabled={!valid} className={primary}>
          {t("smb.open")}
        </button>
      </form>
    </Dialog>
  );
}

interface LoginProps {
  title: string;
  username: string;
  domain: string;
  /** Opens the share with this login; an error is shown here. */
  onLogin: (creds: SmbCredentials) => Promise<void>;
  onClose: () => void;
}

/**
 * Login for one attempt to open a share; nothing is saved. The typed password
 * stays in the input element, never in React state.
 */
export function SmbLoginDialog({ title, username: storedUser, domain: storedDomain, onLogin, onClose }: LoginProps) {
  const password = useRef<HTMLInputElement>(null);
  const [username, setUsername] = useState(storedUser);
  const [domain, setDomain] = useState(storedDomain);
  const [hasPassword, setHasPassword] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function login(creds: SmbCredentials) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await onLogin(creds);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!username.trim() || !password.current?.value) return;
    void login({ username: username.trim(), domain: domain.trim() || null, password: password.current.value });
  }

  return (
    <Dialog title={t("smb.login_title")} detail={title} onClose={onClose}>
      <form onSubmit={submit} className="space-y-2.5">
        <input
          autoFocus={!storedUser}
          autoComplete="off"
          spellCheck={false}
          aria-label={t("display.username")}
          placeholder={t("display.username")}
          className={field}
          value={username}
          onChange={(e) => setUsername(e.target.value)}
        />
        <input
          autoComplete="off"
          spellCheck={false}
          aria-label={t("smb.domain")}
          placeholder={t("smb.domain")}
          className={field}
          value={domain}
          onChange={(e) => setDomain(e.target.value)}
        />
        <input
          ref={password}
          type="password"
          autoFocus={!!storedUser}
          autoComplete="off"
          aria-label={t("display.password")}
          placeholder={t("display.password")}
          className={field}
          onChange={(e) => setHasPassword(e.target.value !== "")}
        />
        <p className="text-xs text-slate-500">{t("smb.login_hint")}</p>
        {error && (
          <div className="flex items-start gap-1 text-xs text-red-400">
            <p className="min-w-0 flex-1 select-text whitespace-pre-wrap break-words">{error}</p>
            <CopyButton text={error} />
          </div>
        )}
        <button type="submit" disabled={busy || !username.trim() || !hasPassword} className={primary}>
          {t(busy ? "smb.connecting" : "smb.open")}
        </button>
        <button
          type="button"
          disabled={busy}
          className="w-full rounded-md border border-slate-700 px-4 py-1.5 text-slate-300 hover:bg-slate-800 disabled:opacity-50"
          onClick={() => void login({ windowsSession: true })}
        >
          {t("smb.windows_session")}
        </button>
      </form>
    </Dialog>
  );
}
