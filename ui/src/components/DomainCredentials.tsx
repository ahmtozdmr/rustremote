import { useEffect, useRef, useState } from "react";
import { api, confirmDelete, errorText, type DomainCredential } from "../api";
import { filterDomains, parseDomainNames } from "../domains";
import { t } from "../i18n";
import { input } from "./settingsForm";

interface Props {
  /** Something was stored: hosts may log in with another entry now. */
  onChanged: () => void;
}

/** Entry being edited; `id` is null for a new one. */
type Draft = { id: string | null; names: string; username: string };

const action = "shrink-0 rounded px-1.5 py-0.5 text-xs text-slate-400 hover:bg-slate-700 hover:text-slate-200";

/** Logins per Windows domain, used by RDP hosts of that domain. Saved at once, apart from the dialog. */
export default function DomainCredentials({ onChanged }: Props) {
  const [list, setList] = useState<DomainCredential[] | null>(null);
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Read once on save; the password never enters the state.
  const password = useRef<HTMLInputElement>(null);
  const form = useRef<HTMLFormElement>(null);

  useEffect(() => {
    api
      .domainCredentials()
      .then(setList)
      .catch((err) => setError(errorText(err)));
  }, []);

  const formId = draft && (draft.id ?? "new");
  useEffect(() => {
    if (formId) form.current?.scrollIntoView({ block: "nearest" });
  }, [formId]);

  function edit(next: Draft | null) {
    setError(null);
    setDraft(next);
    if (password.current) password.current.value = "";
  }

  async function run(change: () => Promise<DomainCredential[]>) {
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
    void run(() => api.domainCredentialSave({ id: draft.id, names: parseDomainNames(draft.names), username: draft.username, password: typed }));
  }

  async function remove(entry: DomainCredential) {
    if (await confirmDelete(t("domains.delete_confirm", { name: entry.names[0] }))) await run(() => api.domainCredentialDelete(entry.id));
  }

  const shown = filterDomains(list ?? [], query);

  return (
    <section className="mt-5 border-t border-slate-800 pt-4">
      <h3 className="font-medium">{t("domains.title")}</h3>
      <p className="mb-3 mt-1 text-xs text-slate-500">{t("domains.info")}</p>
      <div className="mb-2 flex items-center gap-2">
        <input
          type="search"
          className={input}
          value={query}
          placeholder={t("domains.search")}
          aria-label={t("domains.search")}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button
          type="button"
          disabled={!list}
          className="shrink-0 rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
          onClick={() => edit({ id: null, names: "", username: "" })}
        >
          {t("domains.add")}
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
          <label className="block space-y-1">
            <span className="text-xs text-slate-400">{t("domains.names")}</span>
            <input
              className={input}
              autoFocus
              value={draft.names}
              placeholder={t("domains.names_example")}
              onChange={(e) => setDraft({ ...draft, names: e.target.value })}
            />
            <span className="block text-xs text-slate-500">{t("domains.names_hint")}</span>
          </label>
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
              {t("domains.save")}
            </button>
          </div>
        </form>
      )}
      {error && !draft && <p className="mb-2 text-xs text-red-400">{error}</p>}
      {list && shown.length === 0 && <p className="text-xs text-slate-500">{t(list.length ? "domains.no_match" : "domains.empty")}</p>}
      {shown.length > 0 && (
        <table className="w-full table-fixed text-left text-xs">
          <thead className="text-slate-500">
            <tr>
              <th className="py-1 pr-2 font-normal">{t("settings.cred.domain")}</th>
              <th className="w-2/5 py-1 pr-2 font-normal">{t("settings.cred.user")}</th>
              <th className="w-28 py-1 font-normal" />
            </tr>
          </thead>
          <tbody>
            {shown.map((entry) => (
              <tr key={entry.id} className="border-t border-slate-800">
                <td className="truncate py-1.5 pr-2" title={entry.names.join(", ")}>
                  {entry.names[0]}
                  {entry.names.length > 1 && <span className="text-slate-500"> {entry.names.slice(1).join(", ")}</span>}
                </td>
                <td className="truncate py-1.5 pr-2" title={entry.username}>
                  {entry.username}
                </td>
                <td className="whitespace-nowrap py-1 text-right">
                  <button
                    type="button"
                    className={action}
                    aria-label={`${t("domains.edit")}: ${entry.names[0]}`}
                    onClick={() => edit({ id: entry.id, names: entry.names.join(", "), username: entry.username })}
                  >
                    {t("domains.edit")}
                  </button>
                  <button type="button" className={action} aria-label={`${t("common.delete")}: ${entry.names[0]}`} onClick={() => void remove(entry)}>
                    {t("common.delete")}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
