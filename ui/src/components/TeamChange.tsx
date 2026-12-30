// How changes of a team list are shown and confirmed.
import { createContext, useContext, useState, type FormEvent, type ReactNode } from "react";
import { errorText, type SerialLine } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { lineText } from "../serial";
import { MANY_HOSTS, nodeDiff, type FieldDiff, type SharedLogin, type TeamChange, type TeamLogin } from "../team";
import Movable from "./Movable";
import { kindTitle } from "./DeviceKindInput";
import { LABELS } from "./nodeFields";
import { input } from "./settingsForm";

const FIELDS: Record<string, string> = {
  name: "editor.name",
  host: "editor.host",
  port: "editor.port",
  folder: "editor.folder",
  login: "team.login",
  description: "editor.description",
  tags: "tags.label",
  icon: "editor.icon",
  protocol: "editor.protocol",
  panel: "editor.panel",
  sftp_access: "SFTP",
  auto_open_sftp: "editor.auto_sftp",
  management: "management.menu",
  device_kind: "kind.label",
  web_ignore_cert_errors: "editor.certificate",
  web_engine: "editor.web_engine",
  web_auto_login: "editor.auto_login",
  rdp_mode: "editor.rdp_mode",
  rdp_resolution: "editor.resolution",
  rdp_no_nla: "editor.rdp_security",
  rdp_no_sound: "editor.rdp_sound",
  rdp_no_clipboard: "editor.rdp_clipboard",
  vnc_view_only: "editor.vnc",
  vnc_no_clipboard: "editor.vnc_clipboard",
  serial_line: "serial.line",
  jump: "jump.label",
  ssh_algorithms: "editor.ssh_algorithms",
};
/** Stored the other way round than the label says. */
const NEGATED = new Set(["rdp_no_nla", "rdp_no_sound", "rdp_no_clipboard", "vnc_no_clipboard"]);

export function loginText(login: TeamLogin | null | undefined, logins: SharedLogin[]): string {
  if (!login) return t("team.login_folder");
  if (login.kind === "shared") {
    const name = logins.find((one) => one.id === login.login)?.name;
    return name === undefined ? t("shared.gone") : t("shared.login_kind", { name });
  }
  if (login.kind === "domain") return t("team.login_kind_domain", { domain: login.domain });
  return login.username ? t("team.login_kind_user", { user: login.username }) : t("team.login_kind_own");
}

/** Names of hosts by their id. */
export const HostNames = createContext<(id: string) => string | undefined>(() => undefined);

function valueText(field: string, value: unknown, logins: SharedLogin[], nameOf: (id: string) => string | undefined): string {
  if (field === "login") return loginText(value as TeamLogin | null, logins);
  if (field === "folder") return value ? String(value) : t("team.top");
  if (field === "web_ignore_cert_errors" && typeof value === "boolean") return t(value ? "team.cert_ignored" : "team.cert_checked");
  if (value === null || value === "") return "–";
  if (field === "jump") return nameOf(String(value)) ?? t("jump.gone");
  if (field === "device_kind") return kindTitle(String(value));
  if (typeof value === "boolean") return t(value !== NEGATED.has(field) ? "opt.on" : "opt.off");
  if (Array.isArray(value)) return value.join(", ");
  if (field === "serial_line") return lineText(value as SerialLine);
  if (typeof value === "object") return JSON.stringify(value);
  return LABELS[String(value)] ? t(LABELS[String(value)]!) : String(value);
}

const fieldName = (field: string) => (FIELDS[field] ? t(FIELDS[field]!) : field);
export const fieldNames = (fields: FieldDiff[]) => fields.map((d) => fieldName(d.field)).join(", ");

/** One changed folder or host: what it is about and every field that differs. */
export function ChangeView({ change, logins, before, after }: { change: TeamChange; logins: SharedLogin[]; before?: string; after?: string }) {
  const { old, new: next } = change;
  const nameOf = useContext(HostNames);
  const what = !old ? "team.change_new" : !next ? "team.change_delete" : "team.change_edit";
  const diff = next ? nodeDiff(change) : [];
  return (
    <div data-change={change.id} className="space-y-1 rounded border border-slate-800 bg-slate-950/50 p-2 text-xs">
      <p>
        <span className={`mr-1.5 rounded px-1 ${!old ? "bg-emerald-900/50 text-emerald-200" : !next ? "bg-red-900/50 text-red-200" : "bg-slate-700/60 text-slate-200"}`}>{t(what)}</span>
        <span className="font-medium">{(old ?? next)?.name}</span>
        {!next && change.oldFolder && <span className="text-slate-500"> · {change.oldFolder}</span>}
      </p>
      {!next && old?.type === "folder" && change.hosts > 0 && <p className="text-red-300">{t("team.delete_inside", { n: change.hosts })}</p>}
      {!next && old?.type === "host" && <p className="select-text text-slate-400">{old.host}</p>}
      {change.stale && <p className="text-amber-400">{t("team.stale")}</p>}
      {diff.length > 0 && (
        <table className="w-full table-fixed">
          {old && before && (
            <thead>
              <tr className="text-left text-slate-500">
                <th className="w-28" />
                <th className="font-normal">{before}</th>
                <th className="font-normal">{after}</th>
              </tr>
            </thead>
          )}
          <tbody>
            {diff.map((d) => (
              <tr key={d.field} data-field={d.field} className="align-top">
                <td className="w-28 pr-2 text-slate-500">{fieldName(d.field)}</td>
                {old && <td className={`select-text break-words pr-2 text-slate-400 ${before ? "" : "line-through"}`}>{valueText(d.field, d.old, logins, nameOf)}</td>}
                <td className="select-text break-words text-slate-100">{valueText(d.field, d.new, logins, nameOf)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

interface DeleteProps {
  /** Names of the chosen folders and hosts. */
  names: string[];
  hosts: number;
  /** Only propose it to the administrators. */
  propose: boolean;
  onDelete: (note: string | null) => Promise<void>;
  onClose: () => void;
}

/** Asks before something is deleted from a list; many hosts need their number typed. */
export function TeamDeleteDialog({ names, hosts, propose, onDelete, onClose }: DeleteProps) {
  const [typed, setTyped] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const many = !propose && hosts >= MANY_HOSTS;
  const ready = !busy && (!many || typed.trim() === String(hosts));
  useLayer(ESC.dialog, () => void (busy || onClose()));

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!ready) return;
    setBusy(true);
    setError(null);
    try {
      await onDelete(propose ? note : null);
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable as="form" role="dialog" aria-label={t("team.delete_title")} className="w-[28rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm" onSubmit={(e) => void submit(e)}>
        <h2 className="text-base font-semibold">{t(propose ? "team.propose_delete" : "team.delete_title")}</h2>
        <p className="max-h-32 overflow-y-auto break-words font-medium">{names.join(", ")}</p>
        <p className="text-slate-300">{t(propose ? "team.propose_delete_text" : "team.delete_text", { n: hosts })}</p>
        {propose && <NoteField value={note} onChange={setNote} />}
        {many && (
          <label className="flex items-center gap-2 text-red-300">
            {t("run.type_count", { n: hosts })}
            <input autoFocus className={input} style={{ width: "5rem" }} inputMode="numeric" aria-label={t("run.count")} value={typed} onChange={(e) => setTyped(e.target.value)} />
          </label>
        )}
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" autoFocus={!many} className="rounded-md px-3 py-1.5 hover:bg-slate-800" disabled={busy} onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="submit" disabled={!ready} className={`rounded-md px-3 py-1.5 text-white disabled:opacity-50 ${propose ? "bg-sky-700 hover:bg-sky-600" : "bg-red-700 hover:bg-red-600"}`}>
            {t(propose ? "team.send_proposal" : "common.delete")}
          </button>
        </div>
      </Movable>
    </div>
  );
}

/** Why somebody proposes a change. */
export function NoteField({ value, onChange }: { value: string; onChange: (note: string) => void }) {
  return (
    <label className="block space-y-1">
      <span className="text-slate-400">{t("team.note")}</span>
      <input className={input} autoComplete="off" maxLength={500} value={value} onChange={(e) => onChange(e.target.value)} />
    </label>
  );
}

/** Login of a host or folder of a list: whose account is used. */
export function TeamLoginField({ value, inherited, domains, logins, onChange }: { value: TeamLogin | null; inherited: TeamLogin; domains: string[]; logins: SharedLogin[]; onChange: (login: TeamLogin | null) => void }): ReactNode {
  const kind = value?.kind ?? "folder";
  const pick = (next: string) => {
    if (next === "folder") onChange(null);
    else if (next === "domain") onChange({ kind: "domain", domain: domains[0] ?? "" });
    else if (next === "shared") onChange({ kind: "shared", login: logins[0]?.id ?? "" });
    else onChange({ kind: "own", username: null });
  };
  return (
    <div className={`space-y-1 border-l-2 pl-2 ${value ? "border-sky-500" : "border-transparent"}`}>
      <span className="text-slate-400">{t("team.login")}</span>
      <select className={input} aria-label={t("team.login")} value={kind} onChange={(e) => pick(e.target.value)}>
        <option value="folder">{`${t("team.login_folder")} (${loginText(inherited, logins)})`}</option>
        <option value="own">{t("team.login_kind_own")}</option>
        <option value="domain">{t("team.login_kind_account")}</option>
        {(logins.length > 0 || kind === "shared") && <option value="shared">{t("shared.login_choice")}</option>}
      </select>
      {value?.kind === "shared" && (
        <select className={input} aria-label={t("shared.login_choice")} value={value.login} onChange={(e) => onChange({ kind: "shared", login: e.target.value })}>
          {!logins.some((one) => one.id === value.login) && <option value={value.login}>{t("shared.gone")}</option>}
          {logins.map((one) => (
            <option key={one.id} value={one.id}>
              {`${one.name}${one.username ? ` (${one.username})` : ""} · ${one.group}`}
            </option>
          ))}
        </select>
      )}
      {value?.kind === "own" && (
        <input className={input} autoComplete="off" spellCheck={false} aria-label={t("team.login_user")} placeholder={t("team.login_user")} value={value.username ?? ""} onChange={(e) => onChange({ kind: "own", username: e.target.value || null })} />
      )}
      {value?.kind === "domain" && (
        <>
          <input className={input} autoComplete="off" spellCheck={false} list="team-domains" aria-label={t("editor.domain")} placeholder={t("editor.domain")} value={value.domain} onChange={(e) => onChange({ kind: "domain", domain: e.target.value })} />
          <datalist id="team-domains">
            {domains.map((domain) => (
              <option key={domain} value={domain} />
            ))}
          </datalist>
        </>
      )}
      <p className="text-xs text-slate-500">{t(kind === "shared" ? "shared.login_hint" : "team.login_hint")}</p>
    </div>
  );
}
