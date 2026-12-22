import { useRef, useState } from "react";
import { api, errorText, type Target, type Tree } from "../api";
import { t } from "../i18n";

interface Props {
  target: Target;
  /** The password is in the vault now (`null`), or was typed for this one connection only. */
  onDone: (oneTime: string | null) => void;
  /** Tree after the password was saved to the vault. */
  onTree?: (tree: Tree) => void;
}

/**
 * Asks for the password of a host that has none stored. The typed value stays
 * in the input element, never in React state, and is cleared once handed on.
 */
export default function PasswordPrompt({ target, onDone, onTree }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [save, setSave] = useState(true);
  const [error, setError] = useState<string | null>(null);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const value = input.current?.value ?? "";
    if (!value) return;
    setError(null);
    const keep = save && target.kind === "node";
    try {
      if (keep && target.kind === "node") onTree?.(await api.nodeSetPassword(target.id, value));
    } catch (err) {
      setError(errorText(err));
      return;
    }
    if (input.current) input.current.value = "";
    onDone(keep ? null : value);
  }

  return (
    <form onSubmit={submit} className="absolute w-80 space-y-3 rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl">
      <p className="text-slate-300">{t("display.password_required")}</p>
      <input
        ref={input}
        type="password"
        autoFocus
        autoComplete="off"
        placeholder={t("display.password")}
        className="w-full rounded-md border border-slate-700 bg-slate-950 px-3 py-1.5 outline-none focus:border-sky-500"
      />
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
