import { useEffect, useRef, useState } from "react";
import { api, confirmDelete, errorText, type DeviceList, type DeviceLogin, type LoginProtocol } from "../api";
import { deviceName, filterDevices, LOGIN_PROTOCOLS } from "../devices";
import { t } from "../i18n";
import DeviceImport from "./DeviceImport";
import { input } from "./settingsForm";

interface Props {
  /** Something was stored: hosts may log in with another entry now. */
  onChanged: () => void;
  /** Open the settings page where a master password is set. */
  onSecurity: () => void;
}

/** Entry being edited; `id` is null for a new one. */
type Draft = { id: string | null; ip: string; host: string; protocol: LoginProtocol | null; username: string };

/** More rows than this are not drawn; the search narrows them down. */
const MAX_ROWS = 200;
const COPIED_MS = 3000;

const action = "shrink-0 rounded px-1.5 py-0.5 text-xs text-slate-400 hover:bg-slate-700 hover:text-slate-200";
const EMPTY: Draft = { id: null, ip: "", host: "", protocol: null, username: "" };

/** Logins of single devices, by address. Saved at once, apart from the dialog; passwords are never shown. */
export default function DevicePasswords({ onChanged, onSecurity }: Props) {
  const [list, setList] = useState<DeviceList | null>(null);
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<Draft | null>(null);
  const [importing, setImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Read once on save; the password never enters the state.
  const password = useRef<HTMLInputElement>(null);
  const form = useRef<HTMLFormElement>(null);

  useEffect(() => {
    api
      .deviceLogins()
      .then(setList)
      .catch((err) => setError(errorText(err)));
  }, []);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(null), COPIED_MS);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const formId = draft && (draft.id ?? "new");
  useEffect(() => {
    if (formId) form.current?.scrollIntoView({ block: "nearest" });
  }, [formId]);

  function edit(next: Draft | null) {
    setError(null);
    setDraft(next);
    if (password.current) password.current.value = "";
  }

  async function run(change: () => Promise<DeviceList>) {
    setBusy(true);
    setError(null);
    try {
      setList(await change());
      edit(null);
      onChanged();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  function save() {
    if (!draft) return;
    const typed = password.current?.value || null;
    if (!draft.id && !typed) return setError(t("domains.need_password"));
    void run(() => api.deviceLoginSave({ ...draft, password: typed }));
  }

  async function remove(entries: DeviceLogin[], question: string) {
    if (await confirmDelete(question)) await run(() => api.deviceLoginsDelete(entries.map((e) => e.id)));
  }

  async function copy(entry: DeviceLogin) {
    setError(null);
    try {
      await api.deviceLoginCopyPassword(entry.id);
      setCopied(entry.id);
    } catch (err) {
      setError(errorText(err));
    }
  }

  const entries = list?.entries ?? [];
  const found = filterDevices(entries, query);
  const ready = !!list?.protected;

  return (
    <section>
      <p className="mb-3 text-xs text-slate-500">{t("devices.info")}</p>
      {list && !list.protected && (
        <div className="mb-3 flex items-center gap-3 rounded-md border border-amber-700 bg-amber-950/30 p-3 text-xs text-amber-300">
          <p className="flex-1">{t("devices.need_master")}</p>
          <button type="button" className="shrink-0 rounded-md border border-amber-700 px-3 py-1.5 hover:bg-amber-900/40" onClick={onSecurity}>
            {t("devices.set_master")}
          </button>
        </div>
      )}
      <div className="mb-2 flex items-center gap-2">
        <input
          type="search"
          className={input}
          value={query}
          placeholder={t("devices.search")}
          aria-label={t("devices.search")}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button
          type="button"
          disabled={!ready}
          className="shrink-0 rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
          onClick={() => setImporting(true)}
        >
          {t("devices.import")}
        </button>
        <button
          type="button"
          disabled={!ready}
          className="shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50"
          onClick={() => edit(EMPTY)}
        >
          {t("devices.add")}
        </button>
      </div>
      {draft && (
        <form
          ref={form}
          key={formId}
          className="mb-3 space-y-2 rounded-md border border-slate-700 p-3"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <div className="flex gap-2">
            <label className="block flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("devices.ip")}</span>
              <input className={input} autoFocus value={draft.ip} placeholder="192.0.2.5" onChange={(e) => setDraft({ ...draft, ip: e.target.value })} />
            </label>
            <label className="block flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("devices.host")}</span>
              <input className={input} value={draft.host} placeholder="pve1.example.com" onChange={(e) => setDraft({ ...draft, host: e.target.value })} />
            </label>
            <label className="block w-36 space-y-1">
              <span className="text-xs text-slate-400">{t("devices.protocol")}</span>
              <select className={input} value={draft.protocol ?? ""} onChange={(e) => setDraft({ ...draft, protocol: LOGIN_PROTOCOLS.find((p) => p === e.target.value) ?? null })}>
                <option value="">{t("devices.every")}</option>
                {LOGIN_PROTOCOLS.map((p) => (
                  <option key={p} value={p}>
                    {p.toUpperCase()}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="flex gap-2">
            <label className="block flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("settings.cred.user")}</span>
              <input className={input} value={draft.username} onChange={(e) => setDraft({ ...draft, username: e.target.value })} />
            </label>
            <label className="block flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("settings.cred.password")}</span>
              <input
                ref={password}
                type="password"
                autoComplete="new-password"
                className={input}
                placeholder={draft.id ? `•••••••• (${t("editor.pw_change")})` : ""}
              />
            </label>
          </div>
          <div className="flex items-center justify-end gap-2">
            {error && <p className="mr-auto text-xs text-red-400">{error}</p>}
            <button type="button" className="rounded-md px-3 py-1 hover:bg-slate-800" onClick={() => edit(null)}>
              {t("common.cancel_btn")}
            </button>
            <button type="submit" disabled={busy} className="rounded-md bg-sky-700 px-3 py-1 text-white hover:bg-sky-600 disabled:opacity-50">
              {t("devices.save")}
            </button>
          </div>
        </form>
      )}
      {error && !draft && <p className="mb-2 text-xs text-red-400">{error}</p>}
      {list && found.length === 0 && <p className="text-xs text-slate-500">{t(entries.length ? "devices.no_match" : "devices.empty")}</p>}
      {found.length > 0 && (
        <table className="w-full table-fixed text-left text-xs">
          <thead className="text-slate-500">
            <tr>
              <th className="py-1 pr-2 font-normal">{t("devices.address")}</th>
              <th className="w-14 py-1 pr-2 font-normal">{t("devices.protocol")}</th>
              <th className="w-1/5 py-1 pr-2 font-normal">{t("settings.cred.user")}</th>
              <th className="w-10 py-1 pr-2 text-right font-normal" title={t("devices.hosts_hint")}>
                {t("devices.hosts")}
              </th>
              <th className="w-52 py-1 font-normal" />
            </tr>
          </thead>
          <tbody>
            {found.slice(0, MAX_ROWS).map((entry) => (
              <tr key={entry.id} className="border-t border-slate-800">
                <td className="truncate py-1.5 pr-2" title={deviceName(entry)}>
                  {entry.ip ?? entry.host}
                  {entry.ip && entry.host && <span className="text-slate-500"> {entry.host}</span>}
                </td>
                <td className="py-1.5 pr-2 text-slate-400">{entry.protocol?.toUpperCase() ?? t("devices.every")}</td>
                <td className="truncate py-1.5 pr-2" title={entry.username}>
                  {entry.username || <span className="text-slate-500">{t("devices.no_user")}</span>}
                </td>
                <td className={`py-1.5 pr-2 text-right ${entry.hosts ? "" : "text-slate-600"}`}>{entry.hosts}</td>
                <td className="whitespace-nowrap py-1 text-right">
                  <button type="button" className={action} onClick={() => void copy(entry)} title={t("devices.copy_hint")}>
                    {copied === entry.id ? t("common.copied") : t("devices.copy")}
                  </button>
                  <button
                    type="button"
                    className={action}
                    disabled={!ready}
                    aria-label={`${t("domains.edit")}: ${deviceName(entry)}`}
                    onClick={() => edit({ id: entry.id, ip: entry.ip ?? "", host: entry.host ?? "", protocol: entry.protocol, username: entry.username })}
                  >
                    {t("domains.edit")}
                  </button>
                  <button
                    type="button"
                    className={action}
                    aria-label={`${t("common.delete")}: ${deviceName(entry)}`}
                    onClick={() => void remove([entry], t("devices.delete_confirm", { name: deviceName(entry) }))}
                  >
                    {t("common.delete")}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {entries.length > 0 && (
        <div className="mt-3 flex items-center gap-3 text-xs text-slate-500">
          <span className="flex-1">
            {found.length > MAX_ROWS ? t("devices.first_rows", { n: MAX_ROWS, total: found.length }) : t("devices.count", { n: found.length, total: entries.length })}
          </span>
          <button type="button" className={action} disabled={busy || found.length === 0} onClick={() => void remove(found, t("devices.delete_shown_confirm", { n: found.length }))}>
            {t(query.trim() ? "devices.delete_shown" : "devices.delete_all")}
          </button>
        </div>
      )}
      {importing && (
        <DeviceImport
          onClose={() => setImporting(false)}
          onImported={(next) => {
            setList(next);
            onChanged();
          }}
        />
      )}
    </section>
  );
}
