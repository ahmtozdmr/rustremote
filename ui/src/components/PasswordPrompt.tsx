import { useRef, useState } from "react";
import { api, errorText, type DeviceLogin, type MissingLogin, type Target, type Tree, type TypedLogin } from "../api";
import { t } from "../i18n";

interface Props {
  target: Target;
  /** What to ask for. */
  missing: MissingLogin;
  /** Take the keyboard (default); not while the user types into another terminal in view. */
  focus?: boolean;
  /** Hand the login over also when it was saved. */
  always?: boolean;
  /** The login is in the vault now (`null`), or was typed for this one connection only. */
  onDone: (oneTime: TypedLogin | null) => void;
  /** Tree after the login was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

const field = "w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 outline-none focus:border-sky-500";
const box = "w-80 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl";

/**
 * Asks for the user name and password a host has not stored, or which login of
 * the device list to use. The typed password stays in the input element, never
 * in React state, and is cleared once handed on.
 */
export default function PasswordPrompt({ target, missing, focus = true, always = false, onDone, onTree }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [username, setUsername] = useState("");
  const [save, setSave] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** The login of a management page is not the one of the host. */
  const saveTo = target.kind === "node" && !target.management ? target.id : null;
  const [typing, setTyping] = useState(!missing.choices?.length);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const login: TypedLogin = {
      username: missing.username ? username.trim() : null,
      password: missing.password ? (input.current?.value ?? "") : null,
    };
    if (login.username === "" || login.password === "") return;
    setError(null);
    const keep = save && saveTo !== null;
    try {
      if (keep) onTree?.(await api.nodeSetLogin(saveTo, login));
    } catch (err) {
      setError(errorText(err));
      return;
    }
    if (input.current) input.current.value = "";
    onDone(keep && !always ? null : login);
  }

  /** The choice is remembered as the user name of the host. */
  async function choose(entry: DeviceLogin) {
    setError(null);
    try {
      if (save && saveTo && entry.username) onTree?.(await api.nodeSetLogin(saveTo, { username: entry.username, password: null }));
    } catch (err) {
      setError(errorText(err));
      return;
    }
    onDone({ username: null, password: null, device: entry.id });
  }

  if (!typing && missing.choices) {
    return (
      <div className={`${box} ${always ? "" : "absolute"}`}>
        <p className="text-slate-300">{t(missing.username ? "devices.choose" : "devices.choose_other")}</p>
        <div className="max-h-60 space-y-1 overflow-y-auto">
          {missing.choices.map((entry, i) => (
            <button
              key={entry.id}
              type="button"
              autoFocus={focus && i === 0}
              className="flex w-full items-center gap-2 rounded-md border border-slate-700 px-3 py-1.5 text-left hover:border-sky-600 hover:bg-slate-800 focus:border-sky-500 focus:outline-none"
              onClick={() => void choose(entry)}
            >
              <span className="min-w-0 flex-1 truncate font-mono">{entry.username || t("devices.no_user")}</span>
              {entry.protocol && <span className="text-xs text-slate-500">{entry.protocol.toUpperCase()}</span>}
            </button>
          ))}
        </div>
        {saveTo && (
          <label className="flex items-center gap-2 text-xs text-slate-400">
            <input type="checkbox" checked={save} onChange={(e) => setSave(e.target.checked)} />
            {t("devices.remember")}
          </label>
        )}
        {error && <p className="text-xs text-red-400">{error}</p>}
        <button type="button" className="text-xs text-sky-400 hover:underline" onClick={() => setTyping(true)}>
          {t("devices.type_instead")}
        </button>
      </div>
    );
  }

  return (
    <form onSubmit={submit} className={`${box} ${always ? "" : "absolute"}`}>
      <p className="text-slate-300">{t(!missing.username ? "display.password_required" : missing.password ? "display.login_required" : "display.username_required")}</p>
      {missing.username && (
        <input
          autoFocus={focus}
          autoComplete="off"
          spellCheck={false}
          placeholder={t("display.username")}
          aria-label={t("display.username")}
          className={field}
          value={username}
          onChange={(e) => setUsername(e.target.value)}
        />
      )}
      {missing.password && (
        <input
          ref={input}
          type="password"
          autoFocus={focus && !missing.username}
          autoComplete="off"
          placeholder={t("display.password")}
          aria-label={t("display.password")}
          className={field}
        />
      )}
      {saveTo && (
        <label className="flex items-center gap-2 text-xs text-slate-400">
          <input type="checkbox" checked={save} onChange={(e) => setSave(e.target.checked)} />
          {t("display.save_password")}
        </label>
      )}
      {error && <p className="text-xs text-red-400">{error}</p>}
      <button type="submit" className="w-full rounded-md bg-sky-600 py-1.5 font-medium text-white hover:bg-sky-500">
        {t("display.connect")}
      </button>
    </form>
  );
}
