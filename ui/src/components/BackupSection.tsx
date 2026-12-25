import { useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, type AppSettings, type AutoBackupStatus } from "../api";
import { useConfigList } from "../configListStore";
import { getLang, t } from "../i18n";
import CopyButton from "./CopyButton";
import { Check, input, Row } from "./settingsForm";

interface Props {
  value: AppSettings["backup"];
  /** Advanced mode, as chosen in the open settings. */
  advanced: boolean;
  /** Windows deletes the data folder of a Store copy when it is uninstalled. */
  store: boolean;
  status: AutoBackupStatus | null;
  /** This person is administrator of a team list. */
  teamAdmin: boolean;
  onChange: (patch: Partial<AppSettings["backup"]>) => void;
  onStatus: (status: AutoBackupStatus) => void;
  /** Show the backup of device configurations, which has a window of its own. */
  onConfig: () => void;
  /** Settings would be lost by leaving. */
  unsaved: boolean;
}

const button = "shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50";
const when = (secs: number) => new Date(secs * 1000).toLocaleString(getLang());

/** Settings > Backup: automatic `.rustbackup` files while the vault is open. */
export default function BackupSection({ value, advanced, store, status, teamAdmin, onChange, onStatus, onConfig, unsaved }: Props) {
  // Typed passwords stay in the inputs and are cleared once stored.
  const pw = useRef<HTMLInputElement>(null);
  const again = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  async function savePassword() {
    const typed = pw.current?.value ?? "";
    if ([...typed].length < 8) return setMessage({ ok: false, text: t("export.password_short") });
    if (typed !== again.current?.value) return setMessage({ ok: false, text: t("export.password_mismatch") });
    try {
      await api.autoBackupSetPassword(typed);
      if (pw.current) pw.current.value = "";
      if (again.current) again.current.value = "";
      onStatus(await api.autoBackupStatus());
      setMessage({ ok: true, text: t("backup.password_saved") });
    } catch (err) {
      setMessage({ ok: false, text: errorText(err) });
    }
  }

  async function backupNow() {
    setBusy(true);
    setMessage(null);
    try {
      const run = await api.autoBackupNow(value.dir);
      if (status) onStatus({ ...status, ...run });
      if (!run.lastError) setMessage({ ok: true, text: t("backup.done") });
    } catch (err) {
      setMessage({ ok: false, text: errorText(err) });
    } finally {
      setBusy(false);
    }
  }

  const list = useConfigList();
  const lastError =
    status?.lastError === "no_password" ? t("backup.need_password") : status?.lastError === "unreadable" ? t("backup.unreadable") : status?.lastError;
  return (
    <>
      <p className="mb-3 text-xs text-slate-500">{t("backup.info")}</p>
      {teamAdmin && <p className="mb-3 text-xs text-slate-300">{t("backup.team_admin")}</p>}
      <Row label={t("backup.enabled")} hint={t("backup.enabled.hint")}>
        <Check checked={value.enabled} onChange={(enabled) => onChange({ enabled })} />
      </Row>
      <Row label={t("backup.frequency")}>
        <select className={input} value={value.frequency} onChange={(e) => onChange({ frequency: e.target.value as "daily" | "weekly" })}>
          <option value="daily">{t("backup.daily")}</option>
          <option value="weekly">{t("backup.weekly")}</option>
        </select>
      </Row>
      <Row label={t("backup.keep")} hint={t("backup.keep.hint")}>
        <select className={input} value={value.keep} onChange={(e) => onChange({ keep: Number(e.target.value) })}>
          {[...new Set([5, 10, 30, value.keep])].sort((a, b) => a - b).map((n) => (
            <option key={n} value={n}>
              {t("backup.keep_n", { n })}
            </option>
          ))}
        </select>
      </Row>
      <Row label={t("backup.dir")} hint={t("backup.dir.hint")}>
        <input
          className={input}
          value={value.dir ?? ""}
          placeholder={status?.defaultDir ?? "backups"}
          onChange={(e) => onChange({ dir: e.target.value || null })}
        />
        <button
          type="button"
          className={button}
          onClick={async () => {
            const dir = await open({ directory: true, multiple: false, defaultPath: value.dir ?? undefined });
            if (typeof dir === "string") onChange({ dir });
          }}
        >
          {t("common.browse")}
        </button>
      </Row>
      {store && !value.dir && <p className="text-xs text-amber-400">{t("backup.store_warning")}</p>}

      <h3 className="mb-1 mt-4 font-semibold">{t("import.backup_password")}</h3>
      <p className="mb-2 text-xs text-slate-500">
        {t("backup.password_info")}{" "}
        {status && (
          <span className={status.hasPassword ? "text-emerald-400" : "text-amber-400"}>
            {t(status.hasPassword ? "backup.password_set" : "backup.password_missing")}
          </span>
        )}
      </p>
      <form
        className="flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void savePassword();
        }}
      >
        <input ref={pw} className={input} type="password" autoComplete="new-password" placeholder={t("export.password_new")} aria-label={t("export.password_new")} />
        <input ref={again} className={input} type="password" autoComplete="new-password" placeholder={t("export.password_again")} aria-label={t("export.password_again")} />
        <button type="submit" className={button}>
          {t(status?.hasPassword ? "backup.password_change" : "backup.password_save")}
        </button>
      </form>

      <div className="mt-5 flex items-center gap-3 border-t border-slate-800 pt-4">
        <button type="button" className={button} disabled={busy || !status?.hasPassword} onClick={() => void backupNow()}>
          {t(busy ? "backup.running" : "backup.now")}
        </button>
        <span className="min-w-0 text-xs text-slate-400">
          {t("backup.last")} {status?.lastSuccess ? when(status.lastSuccess) : t("backup.never")}
          {status?.lastSuccess && status.lastHosts !== null && (
            <span className="block text-emerald-400">{t("backup.checked", { hosts: status.lastHosts, folders: status.lastFolders ?? 0 })}</span>
          )}
          {status?.lastFile && <span className="block select-text break-all font-mono text-slate-500">{status.lastFile}</span>}
        </span>
      </div>
      {message && <p className={`mt-2 ${message.ok ? "text-emerald-400" : "text-red-400"}`}>{message.text}</p>}
      {lastError && status?.lastErrorAt && (
        <div role="alert" className="mt-2 flex items-start gap-2 text-xs text-red-400">
          <span className="select-text break-words">{t("backup.failed", { time: when(status.lastErrorAt), error: lastError })}</span>
          <CopyButton text={lastError} />
        </div>
      )}
      {(advanced || list?.enabled) && <div className="mt-5 flex items-center gap-3 border-t border-slate-800 pt-4">
        <button type="button" className={button} disabled={unsaved} title={unsaved ? t("daily.save_first") : undefined} onClick={onConfig}>
          {t("daily.button")}
        </button>
        <span className="min-w-0 text-xs text-slate-400">
          {t("daily.settings_info")} <span className={list?.enabled ? "text-emerald-400" : ""}>{t(list?.enabled ? "daily.is_on" : "daily.is_off")}</span>
        </span>
      </div>}
    </>
  );
}
