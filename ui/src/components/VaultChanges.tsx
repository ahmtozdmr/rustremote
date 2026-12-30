import { useEffect, useRef } from "react";
import type { VaultChange, VaultChanges as Changes } from "../api";
import { t, useLang } from "../i18n";

interface Props {
  changes: Changes;
  busy: boolean;
  error: string | null;
  onAccept: () => void;
  onLock: () => void;
}

/** The key waits in memory, so not for ever. */
const WAIT_MS = 10 * 60_000;

const SETTINGS: Record<string, string> = {
  ask_new_host_keys: "settings.ask_new_host_keys",
  check_rdp_certificates: "settings.check_rdp_certificates",
  modern_ssh_only: "settings.modern_ssh_only",
  auto_lock_minutes: "settings.auto_lock",
  lock_closes_sessions: "settings.lock_closes_sessions",
  lock_with_windows: "settings.lock_with_windows",
  smb_require_encryption: "settings.smb.encryption",
};

const shown = (value: string) => (value === "true" ? t("changes.on") : value === "false" ? t("changes.off") : value);

function name(change: VaultChange): string {
  if (change.kind === "seal") return t("changes.seal_gone");
  return change.kind === "setting" ? t(SETTINGS[change.name] ?? change.name) : change.name;
}

/** Instead of the open vault: somebody wrote to its file without the password. */
export default function VaultChanges({ changes, busy, error, onAccept, onLock }: Props) {
  useLang();
  const lock = useRef(onLock);
  lock.current = onLock;
  useEffect(() => {
    const timer = window.setTimeout(() => lock.current(), WAIT_MS);
    return () => window.clearTimeout(timer);
  }, []);
  const more = changes.total - changes.list.length;
  return (
    <div className="flex h-full items-center justify-center p-4">
      <div role="alertdialog" aria-labelledby="changes-title" className="flex max-h-full w-[38rem] flex-col gap-3 rounded-xl border border-amber-700 bg-slate-900 p-6 shadow-xl">
        <h1 id="changes-title" className="text-lg font-semibold text-amber-400">
          {t("changes.title")}
        </h1>
        <p className="text-sm text-slate-300">{t("changes.intro")}</p>
        <ul className="min-h-0 flex-1 divide-y divide-slate-800 overflow-y-auto rounded-md border border-slate-800 bg-slate-950 text-sm">
          {changes.list.map((change, i) => (
            <li key={i} className="px-3 py-1.5">
              <div className="flex gap-3">
                <span className="min-w-0 flex-1 break-words text-slate-200">{name(change)}</span>
                {change.kind !== "seal" && (
                  <span className="shrink-0 text-xs text-slate-400">
                    {t(`changes.kind.${change.kind}`)} · {t(`changes.how.${change.how}`)}
                  </span>
                )}
              </div>
              {(change.was || change.now) && (
                <div className="font-mono text-xs break-all text-slate-400">
                  {change.was && <div>{t("changes.was", { value: shown(change.was) })}</div>}
                  {change.now && <div className="text-amber-300">{t("changes.now", { value: shown(change.now) })}</div>}
                </div>
              )}
            </li>
          ))}
          {more > 0 && <li className="px-3 py-1.5 text-xs text-slate-400">{t("changes.more", { n: more })}</li>}
        </ul>
        <p className="text-xs text-slate-400">{t("changes.advice")}</p>
        {error && <p className="text-sm text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" disabled={busy} onClick={onAccept} className="rounded-md border border-slate-700 px-4 py-2 text-sm text-slate-300 hover:bg-slate-800 disabled:opacity-50">
            {t("changes.accept")}
          </button>
          <button type="button" autoFocus disabled={busy} onClick={onLock} className="rounded-md bg-sky-600 px-4 py-2 text-sm font-medium text-white hover:bg-sky-500 disabled:opacity-50">
            {t("changes.lock")}
          </button>
        </div>
      </div>
    </div>
  );
}
