import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api, confirmDelete, errorText } from "../api";
import { getLang, t } from "../i18n";
import { needsSpare, type TeamDetails, type TeamGroup, type TeamList, type TeamPast, type TeamPerson, type TeamRequest, type TeamState } from "../team";
import CopyButton from "./CopyButton";
import { input } from "./settingsForm";
import { ChangeView } from "./TeamChange";
import { SharedLogins, Usage } from "./TeamShared";

export const button = "rounded-md border border-slate-700 px-2.5 py-1 text-xs hover:bg-slate-800 disabled:opacity-50";
export const primary = "rounded-md bg-sky-700 px-2.5 py-1 text-xs text-white hover:bg-sky-600 disabled:opacity-50";
const at = (unixSeconds: number) => new Date(unixSeconds * 1000).toLocaleString(getLang());

export type Tab = "todo" | "people" | "shared" | "usage" | "trash" | "history" | "rules" | "sent";
export type Act = (work: () => Promise<TeamState>) => Promise<boolean>;

interface Props {
  list: TeamList;
  /** Changes when the lists were read again. */
  revision: unknown;
  onState: (state: TeamState) => void;
  /** Tab to start with. */
  start?: Tab;
  onMakeSpare: () => void;
}

/** Everything about one list beside its hosts. Administrators manage it here, others see what became of their requests. */
export default function TeamManage({ list, revision, onState, start, onMakeSpare }: Props) {
  const [tab, setTab] = useState<Tab>(start ?? (list.isAdmin ? "todo" : "sent"));
  const [details, setDetails] = useState<TeamDetails | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setDetails(await api.teamDetails(list.id));
    } catch (err) {
      setError(errorText(err));
    }
  }, [list.id]);
  useEffect(() => void load(), [load, revision]);

  const act: Act = async (work) => {
    setBusy(true);
    setError(null);
    try {
      onState(await work());
      return true;
    } catch (err) {
      setError(errorText(err));
      // Somebody else was faster: show what there is now.
      void api.teamState().then(onState).catch(() => undefined);
      return false;
    } finally {
      setBusy(false);
    }
  };

  const waiting = list.requests + list.conflicts;
  const tabs: [Tab, string][] = list.isAdmin
    ? [
        ["todo", waiting ? `${t("team.tab_todo")} (${waiting})` : t("team.tab_todo")],
        ["people", t("team.tab_people")],
        ["shared", t("shared.tab")],
        ...(list.usageLog ? [["usage", t("shared.tab_usage")] as [Tab, string]] : []),
        ["trash", t("team.tab_trash")],
        ["history", t("team.tab_history")],
        ["rules", t("team.tab_rules")],
      ]
    : [
        ["sent", t("team.tab_sent")],
        ["history", t("team.tab_history")],
      ];

  return (
    <div className="space-y-3" data-team-manage={list.id}>
      <div role="tablist" className="flex flex-wrap gap-1 border-b border-slate-800 pb-2">
        {tabs.map(([id, label]) => (
          <button key={id} type="button" role="tab" aria-selected={tab === id} data-tab={id} className={`rounded px-2.5 py-1 text-xs ${tab === id ? "bg-slate-700 text-white" : "text-slate-400 hover:bg-slate-800"}`} onClick={() => setTab(id)}>
            {label}
          </button>
        ))}
      </div>
      <fieldset disabled={busy} className="space-y-3">
        {!details ? <p className="text-xs text-slate-500">{t("app.loading")}</p> : tab === "todo" ? (
          <Todo list={list} details={details} act={act} />
        ) : tab === "people" ? (
          <People list={list} details={details} act={act} onMakeSpare={onMakeSpare} />
        ) : tab === "shared" ? (
          <SharedLogins list={list} details={details} act={act} />
        ) : tab === "usage" ? (
          <Usage list={list} />
        ) : tab === "trash" ? (
          <Trash list={list} details={details} act={act} />
        ) : tab === "history" ? (
          <History list={list} act={act} />
        ) : tab === "rules" ? (
          <Rules list={list} details={details} act={act} />
        ) : (
          <Sent details={details} />
        )}
      </fieldset>
      {error && <p className="select-text whitespace-pre-line text-xs text-red-400">{error}</p>}
    </div>
  );
}

const Empty = ({ text }: { text: string }) => <p className="py-2 text-xs text-slate-500">{text}</p>;

function Todo({ list, details, act }: { list: TeamList; details: TeamDetails; act: Act }) {
  const { conflicts, requests } = details;
  if (conflicts.length + requests.length === 0) return <Empty text={t("team.todo_none")} />;
  return (
    <>
      {conflicts.map(({ keptBy, otherBy, change }) => (
        <section key={change.id} data-conflict={change.id} className="space-y-2 rounded-md border border-amber-800 p-3">
          <p className="text-xs text-amber-200">{t(change.new ? "team.conflict" : "team.conflict_deleted", { kept: keptBy, other: otherBy })}</p>
          <ChangeView change={change} logins={list.shared} before={keptBy} after={otherBy} />
          <div className="flex flex-wrap gap-2">
            <button type="button" className={button} onClick={() => void act(() => api.teamSettle(list.id, change.id, false))}>
              {t("team.keep_of", { name: keptBy })}
            </button>
            <button type="button" className={button} onClick={() => void act(() => api.teamSettle(list.id, change.id, true))}>
              {t(change.new ? "team.keep_of" : "team.delete_anyway", { name: otherBy })}
            </button>
          </div>
        </section>
      ))}
      {requests.map((request) => (
        <RequestView key={request.id} list={list} request={request} groups={details.groups} act={act} />
      ))}
    </>
  );
}

function RequestView({ list, request, groups, act }: { list: TeamList; request: TeamRequest; groups: TeamGroup[]; act: Act }) {
  const [same, setSame] = useState(false);
  const [chosen, setChosen] = useState<string[]>([]);
  const answer = (accept: boolean) => void act(() => api.teamAnswer(list.id, request.id, accept, chosen));
  return (
    <section data-request={request.id} className="space-y-2 rounded-md border border-slate-800 p-3">
      <p className="text-sm">
        <span className="font-medium">{request.name}</span> <span className="text-xs text-slate-400">{t(request.join ? "team.asks_join" : "team.asks_change")}</span>
        <span className="float-right text-xs text-slate-500">{at(request.at)}</span>
      </p>
      {request.join && (
        <>
          <p className="select-text text-center font-mono text-lg tracking-wider">{request.code}</p>
          <label className="flex items-start gap-2 text-xs text-slate-300">
            <input type="checkbox" className="mt-0.5" checked={same} onChange={(e) => setSame(e.target.checked)} />
            {t("team.compared", { name: request.name })}
          </label>
          {groups.length > 0 && (
            <fieldset className="text-xs">
              <legend className="mb-1 text-slate-400">{t("shared.join_groups")}</legend>
              <span className="flex flex-wrap gap-x-4 gap-y-1">
                {groups.map((group) => (
                  <label key={group.id} className="flex items-center gap-1.5">
                    <input type="checkbox" data-join-group={group.name} checked={chosen.includes(group.id)} onChange={(e) => setChosen(e.target.checked ? [...chosen, group.id] : chosen.filter((id) => id !== group.id))} />
                    {group.name}
                  </label>
                ))}
              </span>
            </fieldset>
          )}
        </>
      )}
      {request.note && <p className="select-text whitespace-pre-wrap text-xs text-slate-300">“{request.note}”</p>}
      {request.changes.map((change) => (
        <ChangeView key={change.id} change={change} logins={list.shared} />
      ))}
      {request.sends.map((send) => (
        <p key={`${send.host} ${send.address}`} data-sends={send.host} className="text-xs text-amber-400">
          {t("shared.sends", send)}
        </p>
      ))}
      <div className="flex gap-2">
        <button type="button" className={primary} disabled={request.join && !same} onClick={() => answer(true)}>
          {t("team.accept")}
        </button>
        <button type="button" className={button} onClick={() => answer(false)}>
          {t("team.refuse")}
        </button>
      </div>
    </section>
  );
}

function People({ list, details, act, onMakeSpare }: { list: TeamList; details: TeamDetails; act: Act; onMakeSpare: () => void }) {
  const spares = details.people.filter((person) => person.spare);
  const remove = async ({ key, name, spare, knows, spares: made }: TeamPerson) => {
    const text = [t(spare ? "team.spare_remove_confirm" : "team.person_remove_confirm", { name })];
    if (knows.length > 0) text.push(t(spare ? "team.spare_knows" : "shared.leaver_knows", { logins: knows.join(", ") }));
    if (made.length > 0) text.push(t("team.spares_made", { names: made.join(", ") }));
    if (await confirmDelete(text.join("\n\n"))) await act(() => api.teamMemberRemove(list.id, key));
  };
  const setAdmin = async ({ key, admin, spares: made }: TeamPerson) => {
    if (made.length > 0 && !(await confirmDelete(t("team.spares_made", { names: made.join(", ") }), t("team.make_member")))) return;
    await act(() => api.teamSetAdmin(list.id, key, !admin));
  };
  return (
    <>
      <p className="text-xs text-slate-500">{t("team.people_hint")}</p>
      <ul className="divide-y divide-slate-800">
        {details.people.filter((person) => !person.spare).map((person) => (
          <li key={person.key} data-person={person.name} className="flex items-center gap-2 py-1.5 text-sm">
            <span className="min-w-0 flex-1 truncate">
              {person.name}
              {person.me && <span className="text-slate-500"> ({t("team.me")})</span>} <span className="select-text font-mono text-xs text-slate-500">{person.code}</span>
            </span>
            <span className={`rounded px-1.5 text-xs ${person.admin ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-300"}`}>{t(person.admin ? "team.role_admin" : "team.role_member")}</span>
            {!person.me && (
              <>
                <button type="button" className={button} onClick={() => void setAdmin(person)}>
                  {t(person.admin ? "team.make_member" : "team.make_admin")}
                </button>
                <button type="button" className={`${button} text-red-400`} onClick={() => void remove(person)}>
                  {t("common.remove")}
                </button>
              </>
            )}
          </li>
        ))}
      </ul>
      <p className="text-xs text-slate-500">{t("team.leaver_hint")}</p>
      <section data-spares className="space-y-2 border-t border-slate-800 pt-3">
        <h4 className="text-sm font-medium">{t("team.spare_key")}</h4>
        {needsSpare(list) && <p className="text-xs text-amber-400">{t("team.one_admin")}</p>}
        <p className="text-xs text-slate-500">{t("team.spare_info")}</p>
        {spares.length > 0 && (
          <ul className="divide-y divide-slate-800">
            {spares.map((spare) => (
              <li key={spare.key} data-spare={spare.name} className="flex items-center gap-2 py-1.5 text-sm">
                <span className="min-w-0 flex-1 truncate">{spare.name}</span>
                <button type="button" className={`${button} text-red-400`} onClick={() => void remove(spare)}>
                  {t("common.remove")}
                </button>
              </li>
            ))}
          </ul>
        )}
        <button type="button" data-make-spare className={button} onClick={onMakeSpare}>
          {t("team.spare_make")}
        </button>
      </section>
    </>
  );
}

function Trash({ list, details, act }: { list: TeamList; details: TeamDetails; act: Act }) {
  if (details.trash.length === 0) return <Empty text={t("team.trash_none")} />;
  return (
    <>
      <p className="text-xs text-slate-500">{t("team.trash_hint")}</p>
      <ul className="divide-y divide-slate-800">
        {details.trash.map((old) => (
          <li key={old.id} data-trash={old.name} className="flex items-center gap-2 py-1.5 text-sm">
            <span className="min-w-0 flex-1 truncate">
              {old.isFolder && "\u{1f4c1} "}
              {old.name} <span className="text-xs text-slate-500">{t("team.deleted_by", { name: old.by, at: at(old.at) })}</span>
            </span>
            <button type="button" className={button} onClick={() => void act(() => api.teamRestore(list.id, old.id))}>
              {t("team.restore")}
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}

function History({ list, act }: { list: TeamList; act: Act }) {
  const [past, setPast] = useState<TeamPast[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let there = true;
    api
      .teamHistory(list.id)
      .then((next) => there && setPast(next))
      .catch((err) => there && setError(errorText(err)));
    return () => {
      there = false;
    };
  }, [list.id, list.rev]);
  if (error) return <p className="whitespace-pre-line text-xs text-red-400">{error}</p>;
  if (!past) return <p className="text-xs text-slate-500">{t("app.loading")}</p>;
  const back = async (old: TeamPast) => {
    if (await confirmDelete(t("team.go_back_confirm", { n: old.rev, at: at(old.at) }), t("team.go_back"))) await act(() => api.teamGoBack(list.id, old.id));
  };
  return (
    <ol className="divide-y divide-slate-800">
      {past.map((old, i) => (
        <li key={old.id} data-rev={old.rev} className="flex items-start gap-2 py-1.5 text-xs">
          <span className="min-w-0 flex-1 space-y-0.5">
            <span className="block">
              <span className="text-slate-300">{at(old.at)}</span> · {old.by} · {t("team.hosts", { n: old.hosts })} <span className="text-slate-500">{t("team.rev", { n: old.rev })}</span>
            </span>
            <span className="block break-words text-slate-400">
              {old.changes.map((change) => `${t(`team.did_${change.what}`)} ${change.name}`).join(", ")}
              {old.count > old.changes.length && ` ${t("team.and_more", { n: old.count - old.changes.length })}`}
              {old.count === 0 && t(i === past.length - 1 ? "team.oldest" : "team.no_host_change")}
            </span>
          </span>
          {list.isAdmin && i > 0 && (
            <button type="button" className={`${button} shrink-0`} onClick={() => void back(old)}>
              {t("team.go_back")}
            </button>
          )}
        </li>
      ))}
    </ol>
  );
}

function Line({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="text-xs text-slate-400">{label}</span>
      {children}
    </label>
  );
}

function Rules({ list, details, act }: { list: TeamList; details: TeamDetails; act: Act }) {
  const [name, setName] = useState(list.name);
  const [proposals, setProposals] = useState(list.proposals);
  const [days, setDays] = useState(String(details.offlineDays));
  const [usageLog, setUsageLog] = useState(list.usageLog);
  const changed = name.trim() !== list.name || proposals !== list.proposals || Number(days) !== details.offlineDays || usageLog !== list.usageLog;
  return (
    <>
      <Line label={t("team.name")}>
        <input className={input} autoComplete="off" value={name} onChange={(e) => setName(e.target.value)} />
      </Line>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={proposals} onChange={(e) => setProposals(e.target.checked)} />
        {t("team.allow_proposals")}
      </label>
      <Line label={t("shared.offline_days")}>
        <input className={`${input} block`} style={{ width: "6rem" }} inputMode="numeric" autoComplete="off" value={days} onChange={(e) => setDays(e.target.value.replace(/\D/g, "").slice(0, 3))} />
      </Line>
      <label className="flex items-start gap-2 text-sm">
        <input type="checkbox" className="mt-1" checked={usageLog} onChange={(e) => setUsageLog(e.target.checked)} />
        <span>
          {t("shared.usage_log")}
          <span className="block text-xs text-slate-500">{t("shared.usage_log_hint")}</span>
        </span>
      </label>
      <button type="button" className={primary} disabled={!changed || !name.trim()} onClick={() => void act(() => api.teamSettings(list.id, name, proposals, Number(days), usageLog))}>
        {t("team.save")}
      </button>
      {list.location.kind === "sftp" ? <ServerScript path={list.location.path} account={list.account ?? ""} /> : <p className="border-t border-slate-800 pt-3 text-xs text-slate-400">{t("team.folder_rights")}</p>}
    </>
  );
}

/** Script for the SFTP server: only there it can be enforced who writes what. */
function ServerScript({ path, account }: { path: string; account: string }) {
  const [folder, setFolder] = useState(path);
  const [admins, setAdmins] = useState(account);
  const [members, setMembers] = useState("");
  const [script, setScript] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const change = (set: (text: string) => void) => (e: { target: { value: string } }) => {
    set(e.target.value);
    setScript(null);
    setError(null);
  };
  const make = () =>
    api
      .teamServerScript(folder, admins, members)
      .then(setScript)
      .catch((err) => setError(errorText(err)));
  return (
    <section className="space-y-2 border-t border-slate-800 pt-3">
      <h3 className="text-sm font-medium">{t("team.script")}</h3>
      <p className="text-xs text-slate-400">{t("team.script_hint")}</p>
      <Line label={t("team.script_folder")}>
        <input className={input} autoComplete="off" spellCheck={false} value={folder} onChange={change(setFolder)} />
      </Line>
      <Line label={t("team.script_admins")}>
        <input className={input} autoComplete="off" spellCheck={false} value={admins} onChange={change(setAdmins)} />
      </Line>
      <Line label={t("team.script_members")}>
        <input className={input} autoComplete="off" spellCheck={false} value={members} onChange={change(setMembers)} />
      </Line>
      <button type="button" className={button} disabled={!admins.trim()} onClick={() => void make()}>
        {t("team.script_make")}
      </button>
      {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
      {script && (
        <div className="relative">
          <textarea readOnly data-script className="h-40 w-full rounded border border-slate-800 bg-slate-950 p-2 font-mono text-[11px]" value={script} />
          <span className="absolute right-3 top-1">
            <CopyButton text={script} />
          </span>
        </div>
      )}
    </section>
  );
}

function Sent({ details }: { details: TeamDetails }) {
  if (details.sent.length === 0) return <Empty text={t("team.sent_none")} />;
  return (
    <ul className="divide-y divide-slate-800">
      {details.sent.map((sent) => (
        <li key={sent.id} data-sent={sent.id} className="flex items-start gap-2 py-1.5 text-xs">
          <span className="min-w-0 flex-1">
            <span className="block">{sent.join ? t("team.sent_join") : sent.names.join(", ")}</span>
            <span className="block text-slate-500">
              {at(sent.at)}
              {sent.note && ` · ${sent.note}`}
            </span>
          </span>
          <span className={sent.accepted === null ? "text-slate-400" : sent.accepted ? "text-emerald-400" : "text-red-400"}>{t(sent.accepted === null ? "team.sent_open" : sent.accepted ? "team.sent_ok" : "team.sent_refused")}</span>
        </li>
      ))}
    </ul>
  );
}
