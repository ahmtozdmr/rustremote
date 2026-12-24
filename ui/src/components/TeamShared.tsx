// Shared logins of a team list: groups, who is in them, and the logins. A password only ever goes in.
import { useEffect, useState } from "react";
import { api, confirmDelete, errorText } from "../api";
import { getLang, t } from "../i18n";
import type { TeamDetails, TeamGroup, TeamList, TeamPerson, TeamUsage } from "../team";
import { button, primary, type Act } from "./TeamManage";
import { input } from "./settingsForm";

const at = (unixSeconds: number) => new Date(unixSeconds * 1000).toLocaleString(getLang());
type Login = TeamGroup["logins"][number];

export function SharedLogins({ list, details, act }: { list: TeamList; details: TeamDetails; act: Act }) {
  const [name, setName] = useState("");
  const members = details.people.filter((person) => !person.admin);
  const add = async () => {
    if (await act(() => api.teamGroupSave(list.id, null, name))) setName("");
  };
  return (
    <>
      <p className="text-xs text-slate-500">{t("shared.hint")}</p>
      {list.unfit && (
        <div data-unfit className="flex items-center gap-2 rounded-md border border-amber-700 p-2 text-xs text-amber-200">
          <span className="flex-1">{t("shared.unfit")}</span>
          <button type="button" className={button} onClick={() => void act(() => api.teamRelock(list.id))}>
            {t("shared.relock")}
          </button>
        </div>
      )}
      {details.groups.map((group) => (
        <GroupView key={group.id} list={list} group={group} groups={details.groups} members={members} act={act} />
      ))}
      <div className="flex gap-2">
        <input
          className={input}
          autoComplete="off"
          aria-label={t("shared.group_name")}
          placeholder={t("shared.group_example")}
          value={name}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            if (name.trim()) void add();
          }}
        />
        <button type="button" data-group-add className={`${button} shrink-0`} disabled={!name.trim()} onClick={() => void add()}>
          {t("shared.group_add")}
        </button>
      </div>
    </>
  );
}

function GroupView({ list, group, groups, members, act }: { list: TeamList; group: TeamGroup; groups: TeamGroup[]; members: TeamPerson[]; act: Act }) {
  /** Login in the form; null = none, "new" = a new one. */
  const [editing, setEditing] = useState<string | null>(null);
  const [name, setName] = useState<string | null>(null);
  const toggle = (person: TeamPerson, inside: boolean) => {
    const others = person.groups.filter((id) => id !== group.id);
    void act(() => api.teamPersonGroups(list.id, person.key, inside ? [...others, group.id] : others));
  };
  const rename = async () => {
    if (name?.trim() && (await act(() => api.teamGroupSave(list.id, group.id, name)))) setName(null);
  };
  const save = async (form: LoginInput) => {
    if (await act(() => api.teamSharedSave(list.id, form))) setEditing(null);
  };
  const remove = async (login: Login) => {
    if (await confirmDelete(t("shared.delete_confirm", { name: login.name }))) await act(() => api.teamSharedDelete(list.id, login.id));
  };
  return (
    <section data-group={group.name} className="space-y-2 rounded-md border border-slate-800 p-3">
      {name === null ? (
        <div className="flex items-center gap-2">
          <h3 className="min-w-0 flex-1 truncate text-sm font-medium">{group.name}</h3>
          <button type="button" className={button} onClick={() => setName(group.name)}>
            {t("menu.rename")}
          </button>
          {group.logins.length === 0 && (
            <button type="button" className={`${button} text-red-400`} onClick={() => void act(() => api.teamGroupDelete(list.id, group.id))}>
              {t("common.delete")}
            </button>
          )}
        </div>
      ) : (
        <div className="flex items-center gap-2">
          <input autoFocus className={input} autoComplete="off" aria-label={t("shared.group_name")} value={name} onChange={(e) => setName(e.target.value)} />
          <button type="button" className={button} disabled={!name.trim()} onClick={() => void rename()}>
            {t("team.save")}
          </button>
          <button type="button" className={button} onClick={() => setName(null)}>
            {t("common.cancel")}
          </button>
        </div>
      )}
      <ul className="divide-y divide-slate-800">
        {group.logins.map((login) =>
          editing === login.id ? (
            <li key={login.id} className="py-2">
              <LoginForm login={login} group={group.id} groups={groups} onSave={(form) => void save(form)} onCancel={() => setEditing(null)} />
            </li>
          ) : (
            <li key={login.id} data-shared={login.name} className="space-y-1 py-1.5 text-xs">
              <div className="flex items-center gap-2">
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-sm">
                    {login.name} {login.username && <span className="font-mono text-xs text-slate-400">{login.username}</span>}
                  </span>
                  <span className="block text-slate-500">
                    {t("team.hosts", { n: login.hosts })} · {t("shared.changed", { name: login.changedBy, at: at(login.changedAt) })}
                  </span>
                </span>
                <button type="button" className={button} onClick={() => setEditing(login.id)}>
                  {t("shared.change")}
                </button>
                <button type="button" className={`${button} text-red-400`} onClick={() => void remove(login)}>
                  {t("common.delete")}
                </button>
              </div>
              {login.rival && <p className="text-amber-400">{t("shared.rival", { name: login.changedBy, other: login.rival })}</p>}
              {login.knownTo.length > 0 && <p className="text-amber-400">{t("shared.known_to", { names: login.knownTo.join(", ") })}</p>}
            </li>
          ),
        )}
      </ul>
      {editing === "new" ? (
        <LoginForm login={null} group={group.id} groups={groups} onSave={(form) => void save(form)} onCancel={() => setEditing(null)} />
      ) : (
        <button type="button" data-shared-add className={button} onClick={() => setEditing("new")}>
          {t("shared.add")}
        </button>
      )}
      <fieldset className="text-xs">
        <legend className="mb-1 text-slate-400">{t("shared.who")}</legend>
        {members.length === 0 && <p className="text-slate-500">{t("shared.no_members")}</p>}
        <span className="flex flex-wrap gap-x-4 gap-y-1">
          {members.map((person) => (
            <label key={person.key} className="flex items-center gap-1.5">
              <input type="checkbox" checked={person.groups.includes(group.id)} onChange={(e) => toggle(person, e.target.checked)} />
              {person.name}
              {!person.hasKey && <span className="text-amber-400">({t("shared.no_key")})</span>}
            </label>
          ))}
        </span>
      </fieldset>
    </section>
  );
}

type LoginInput = Parameters<typeof api.teamSharedSave>[1];

function LoginForm({ login, group, groups, onSave, onCancel }: { login: Login | null; group: string; groups: TeamGroup[]; onSave: (form: LoginInput) => void; onCancel: () => void }) {
  const [form, setForm] = useState({ group, name: login?.name ?? "", username: login?.username ?? "", password: "" });
  const type = (key: "name" | "username" | "password") => (e: { target: { value: string } }) => setForm({ ...form, [key]: e.target.value });
  const label = t(login ? "shared.new_password" : "team.password");
  const ready = !!form.name.trim() && (!!login || !!form.password);
  return (
    <div data-shared-form className="space-y-2 rounded border border-slate-700 p-2">
      <input autoFocus className={input} autoComplete="off" aria-label={t("shared.name")} placeholder={t("shared.name_example")} value={form.name} onChange={type("name")} />
      <div className="flex gap-2">
        <input className={input} autoComplete="off" spellCheck={false} aria-label={t("team.user")} placeholder={t("team.user")} value={form.username} onChange={type("username")} />
        <input type="password" className={input} autoComplete="new-password" aria-label={label} placeholder={login ? t("shared.password_stays") : label} value={form.password} onChange={type("password")} />
      </div>
      {login && groups.length > 1 && (
        <select className={input} aria-label={t("shared.group")} value={form.group} onChange={(e) => setForm({ ...form, group: e.target.value })}>
          {groups.map((one) => (
            <option key={one.id} value={one.id}>
              {one.name}
            </option>
          ))}
        </select>
      )}
      {login && <p className="text-xs text-slate-500">{t("shared.change_hint")}</p>}
      <div className="flex gap-2">
        <button type="button" className={primary} disabled={!ready} onClick={() => onSave({ ...form, id: login?.id ?? null, password: form.password || null })}>
          {t("team.save")}
        </button>
        <button type="button" className={button} onClick={onCancel}>
          {t("common.cancel")}
        </button>
      </div>
    </div>
  );
}

/** Days the overview of connections goes back. */
const USAGE_DAYS = 30;

/** Who opened which host, as their programs report it. */
export function Usage({ list }: { list: TeamList }) {
  const [usage, setUsage] = useState<TeamUsage | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let there = true;
    api
      .teamUsage(list.id, USAGE_DAYS)
      .then((next) => there && setUsage(next))
      .catch((err) => there && setError(errorText(err)));
    return () => {
      there = false;
    };
  }, [list.id]);
  if (error) return <p className="whitespace-pre-line text-xs text-red-400">{error}</p>;
  if (!usage) return <p className="text-xs text-slate-500">{t("app.loading")}</p>;
  return (
    <>
      <p className="text-xs text-slate-500">{t("shared.usage_hint", { n: USAGE_DAYS })}</p>
      {usage.uses.length === 0 ? (
        <p className="py-2 text-xs text-slate-500">{t("shared.usage_none")}</p>
      ) : (
        <table className="w-full table-fixed text-left text-xs">
          <tbody className="divide-y divide-slate-800">
            {usage.uses.map((use, i) => (
              <tr key={i} data-use={use.host}>
                <td className="w-40 py-1 text-slate-400">{at(use.at)}</td>
                <td className="truncate py-1">{use.who}</td>
                <td className="truncate py-1">{use.host}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {usage.more && <p className="text-xs text-slate-500">{t("shared.usage_more")}</p>}
    </>
  );
}
