import { useRef, useState } from "react";
import { api, errorText, type MissingLogin, type Target, type Tree, type TypedLogin } from "../api";
import { t } from "../i18n";

interface Props {
  target: Target;
  /** What to ask for. */
  missing: MissingLogin;
  /** The login is in the vault now (`null`), or was typed for this one connection only. */
  onDone: (oneTime: TypedLogin | null) => void;
  /** Tree after the login was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

const field = "w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 outline-none focus:border-sky-500";

/**
 * Asks for the user name and password a host has not stored. The typed password
 * stays in the input element, never in React state, and is cleared once handed on.
 */
export default function PasswordPrompt({ target, missing, onDone, onTree }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [username, setUsername] = useState("");
  const [save, setSave] = useState(true);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const login: TypedLogin = {
      username: missing.username ? username.trim() : null,
      password: missing.password ? (input.current?.value ?? "") : null,
    };
    if (login.username === "" || login.password === "") return;
    setError(null);
    const keep = save && target.kind === "node";
    try {
      if (keep && target.kind === "node") onTree?.(await api.nodeSetLogin(target.id, login));
    } catch (err) {
      setError(errorText(err));
      return;
    }
    if (input.current) input.current.value = "";
    onDone(keep ? null : login);
  }

  return (
    <form onSubmit={submit} className="absolute w-80 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl">
      <p className="text-slate-300">{t(!missing.username ? "display.password_required" : missing.password ? "display.login_required" : "display.username_required")}</p>
      {missing.username && (
        <input
          autoFocus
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
          autoFocus={!missing.username}
          autoComplete="off"
          placeholder={t("display.password")}
          aria-label={t("display.password")}
          className={field}
        />
      )}
      {target.kind === "node" && (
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
