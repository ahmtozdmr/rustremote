import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, isAppError, type AppError, type Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t } from "../i18n";
import { folderChoices } from "../selection";
import { age, needsSpare, todo, type TeamFound, type TeamList, type TeamLocation, type TeamPlace, type TeamState, type TeamStoreLogin } from "../team";
import Movable from "./Movable";
import CopyButton from "./CopyButton";
import { input } from "./settingsForm";
import TeamManage, { type Tab } from "./TeamManage";

interface Props {
  state: TeamState;
  /** The personal tree, to copy hosts from. */
  own: Tree;
  /** Folder to start a new list with. */
  start: string | null;
  /** List to manage at once. */
  manage: string | null;
  refreshing: boolean;
  onRefresh: () => void;
  onState: (state: TeamState) => void;
  onClose: () => void;
}

type View =
  | { kind: "lists" }
  | { kind: "manage"; id: string; tab?: Tab }
  | { kind: "create" }
  | { kind: "join" }
  | { kind: "place"; list: TeamList }
  | { kind: "invited"; code: string }
  /** Becoming administrator with a spare key, and what to do afterwards. */
  | { kind: "takeOver" }
  | { kind: "tookOver"; list: TeamList }
  /** A spare key was made. */
  | { kind: "spare"; code: string };

/** Heading of a view; the others have the one of the window. */
const TITLES: Partial<Record<View["kind"], string>> = { create: "team.create", join: "team.join", place: "team.change_place", takeOver: "team.spare_use", tookOver: "team.spare_use", spare: "team.spare_key" };

const primary = "rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50";
const plain = "rounded-md px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50";
const small = "rounded-md border border-slate-700 px-2.5 py-1 text-xs hover:bg-slate-800 disabled:opacity-50";

export function ageText(unixSeconds: number | null): string {
  if (unixSeconds === null) return t("team.never");
  const { unit, n } = age(Date.now() / 1000 - unixSeconds);
  return n === 0 ? t("team.now") : t(unit === "minutes" ? "team.minutes" : unit === "hours" ? "team.hours" : "team.days", { n });
}

export function placeText(at: TeamLocation): string {
  return at.kind === "folder" ? at.path : `sftp://${at.host}${at.port === 22 ? "" : `:${at.port}`}${at.path}`;
}

const fileName = (name: string) => name.replace(/[\\/:*?"<>|]/g, "_");

/** Text of a list's problem. */
const problemText = (problem: NonNullable<TeamList["problem"]>) => errorText(problem);

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="text-xs text-slate-400">{label}</span>
      {children}
      {hint && <span className="block text-xs text-slate-500">{hint}</span>}
    </label>
  );
}

/** What is typed about a place; the parts of the other kind are kept while switching. */
interface PlaceForm {
  kind: "folder" | "sftp";
  folder: string;
  host: string;
  port: string;
  path: string;
  login: TeamStoreLogin;
}

const EMPTY_PLACE: PlaceForm = { kind: "folder", folder: "", host: "", port: "22", path: "/", login: { username: "", password: "", keyPath: null } };

function formOf(at: TeamLocation, account: string | null): PlaceForm {
  if (at.kind === "folder") return { ...EMPTY_PLACE, folder: at.path };
  return { ...EMPTY_PLACE, kind: "sftp", host: at.host, port: String(at.port), path: at.path, login: { ...EMPTY_PLACE.login, username: account ?? "" } };
}

const toPlace = (f: PlaceForm): TeamPlace =>
  f.kind === "folder" ? { kind: "folder", path: f.folder } : { kind: "sftp", host: f.host, port: Number(f.port) || 22, path: f.path, login: f.login };

const loginComplete = (login: TeamStoreLogin) => !!login.username.trim() && (!!login.password || !!login.keyPath);
const placeComplete = (f: PlaceForm) => (f.kind === "folder" ? !!f.folder.trim() : !!f.host.trim() && f.path.startsWith("/") && loginComplete(f.login));

async function pickFolder(done: (path: string) => void) {
  const picked = await open({ directory: true, multiple: false });
  if (typeof picked === "string") done(picked);
}

function FolderField({ value, onChange }: { value: string; onChange: (path: string) => void }) {
  return (
    <Field label={t("team.place_folder")} hint={t("team.place_folder_hint")}>
      <span className="flex gap-2">
        <input className={input} autoComplete="off" spellCheck={false} value={value} onChange={(e) => onChange(e.target.value)} />
        <button type="button" className={small} onClick={() => void pickFolder(onChange)}>
          {t("team.pick")}
        </button>
      </span>
    </Field>
  );
}

function StoreLoginFields({ login, onChange }: { login: TeamStoreLogin; onChange: (login: TeamStoreLogin) => void }) {
  const pickKey = async () => {
    const picked = await open({ directory: false, multiple: false });
    if (typeof picked === "string") onChange({ ...login, keyPath: picked });
  };
  return (
    <>
      <div className="flex gap-2">
        <div className="min-w-0 flex-1">
          <Field label={t("team.user")}>
            <input className={input} autoComplete="off" spellCheck={false} value={login.username} onChange={(e) => onChange({ ...login, username: e.target.value })} />
          </Field>
        </div>
        <div className="min-w-0 flex-1">
          <Field label={t("team.password")}>
            <input type="password" autoComplete="off" className={input} value={login.password} onChange={(e) => onChange({ ...login, password: e.target.value })} />
          </Field>
        </div>
      </div>
      <Field label={t("team.key")} hint={login.keyPath ? t("team.key_hint") : undefined}>
        <span className="flex gap-2">
          <input className={input} autoComplete="off" spellCheck={false} value={login.keyPath ?? ""} onChange={(e) => onChange({ ...login, keyPath: e.target.value || null })} />
          <button type="button" className={small} onClick={() => void pickKey()}>
            {t("team.pick")}
          </button>
        </span>
      </Field>
    </>
  );
}

function PlaceFields({ form, onChange }: { form: PlaceForm; onChange: (form: PlaceForm) => void }) {
  return (
    <>
      <fieldset className="flex gap-4">
        <legend className="mb-1 text-xs text-slate-400">{t("team.place")}</legend>
        {(["folder", "sftp"] as const).map((kind) => (
          <label key={kind} className="flex items-center gap-2">
            <input type="radio" name="place" value={kind} checked={form.kind === kind} onChange={() => onChange({ ...form, kind })} />
            {t(kind === "folder" ? "team.place_folder" : "team.place_sftp")}
          </label>
        ))}
      </fieldset>
      {form.kind === "folder" ? (
        <FolderField value={form.folder} onChange={(folder) => onChange({ ...form, folder })} />
      ) : (
        <>
          <div className="flex gap-2">
            <div className="min-w-0 flex-1">
              <Field label={t("team.host")}>
                <input className={input} autoComplete="off" spellCheck={false} value={form.host} onChange={(e) => onChange({ ...form, host: e.target.value })} />
              </Field>
            </div>
            <div className="w-20">
              <Field label={t("team.port")}>
                <input className={input} inputMode="numeric" value={form.port} onChange={(e) => onChange({ ...form, port: e.target.value.replace(/\D/g, "").slice(0, 5) })} />
              </Field>
            </div>
          </div>
          <Field label={t("team.path")}>
            <input className={input} autoComplete="off" spellCheck={false} placeholder="/rustremote" value={form.path} onChange={(e) => onChange({ ...form, path: e.target.value })} />
          </Field>
          <StoreLoginFields login={form.login} onChange={(login) => onChange({ ...form, login })} />
        </>
      )}
    </>
  );
}

/** Lists of the team: their state, joining one, founding one, inviting others. */
export default function TeamDialog({ state, own, start, manage, refreshing, onRefresh, onState, onClose }: Props) {
  const [view, setView] = useState<View>(start ? { kind: "create" } : manage ? { kind: "manage", id: manage } : { kind: "lists" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** Key of an SFTP server the person has to decide about, and what to do afterwards. */
  const [hostKey, setHostKey] = useState<{ err: AppError; again: () => void } | null>(null);
  const [form, setForm] = useState<PlaceForm>(EMPTY_PLACE);
  const [name, setName] = useState("");
  const [myName, setMyName] = useState(state.myName ?? "");
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set(start ? [start] : []));
  const [file, setFile] = useState("");
  const [code, setCode] = useState("");
  const [invite, setInvite] = useState<TeamFound | null>(null);
  // Refreshing starts with the window: what is shown is up to date.
  useEffect(onRefresh, []);

  function show(next: View) {
    setView(next);
    setError(null);
    setHostKey(null);
    setInvite(null);
    setCode("");
    setFile("");
    setForm(next.kind === "place" ? formOf(next.list.location, next.list.account) : EMPTY_PLACE);
  }
  const back = () => (view.kind === "lists" ? onClose() : show({ kind: "lists" }));
  useLayer(ESC.dialog, () => void (busy || back()));

  async function act(work: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setHostKey(null);
    try {
      await work();
    } catch (err) {
      if (isAppError(err) && (err.code === "host_key_unknown" || err.code === "host_key_changed")) setHostKey({ err, again: () => void act(work) });
      else setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  async function trust() {
    if (!hostKey) return;
    const { err, again } = hostKey;
    try {
      await api.trustHost(err.host ?? "", err.port ?? 22, err.fingerprint ?? "");
      again();
    } catch (failed) {
      setError(errorText(failed));
    }
  }

  const finish = (next: TeamState) => {
    onState(next);
    show({ kind: "lists" });
  };

  const create = () => act(async () => finish(await api.teamCreate(name, myName, toPlace(form), [...picked])));
  const move = (list: TeamList) => act(async () => finish(await api.teamMove(list.id, toPlace(form))));
  const openFile = (read: (path: string, code: string) => Promise<TeamFound>) =>
    act(async () => {
      const found = await read(file, code);
      setInvite(found);
      setForm({ ...formOf(found.location, null), folder: found.folder ?? "" });
    });
  const join = () =>
    act(async () => {
      const before = new Set(state.lists.map((list) => list.id));
      const next = await api.teamJoin(file, code, form.kind === "folder" ? form.folder : null, form.kind === "sftp" ? form.login : null);
      finish(next);
      const joined = next.lists.find((list) => !before.has(list.id));
      // The list is there; only the request to the administrators can still fail.
      if (joined?.role === "reader" && (next.myName ?? myName).trim()) onState(await api.teamAskJoin(joined.id, myName));
    });
  const askJoin = (list: TeamList) => act(async () => onState(await api.teamAskJoin(list.id, myName)));

  async function makeInvite(list: TeamList) {
    const path = await save({ defaultPath: `${fileName(list.name)}.rrinvite`, filters: [{ name: t("team.invite_file"), extensions: ["rrinvite"] }] });
    if (!path) return;
    await act(async () => {
      const made = await api.teamInvite(list.id, path);
      show({ kind: "invited", code: made });
    });
  }

  async function makeSpare(list: TeamList) {
    const now = new Date();
    const label = t("team.spare_key");
    const day = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((part) => String(part).padStart(2, "0")).join("-");
    const path = await save({ defaultPath: `${fileName(`${list.name} - ${label} ${day}`)}.rrkey`, filters: [{ name: label, extensions: ["rrkey"] }] });
    if (!path) return;
    await act(async () => {
      const made = await api.teamSpareMake(list.id, path, t("team.spare_name", { name: state.myName ?? "", at: now.toLocaleDateString(getLang()) }));
      onState(made.state);
      show({ kind: "spare", code: made.code });
    });
  }

  const takeOver = () =>
    act(async () => {
      const before = new Set(state.lists.filter((list) => list.isAdmin).map((list) => list.id));
      const next = await api.teamSpareUse(file, code, invite?.known ? null : toPlace(form), myName);
      onState(next);
      const taken = next.lists.find((list) => list.isAdmin && !before.has(list.id));
      show(taken ? { kind: "tookOver", list: taken } : { kind: "lists" });
    });

  async function leave(list: TeamList) {
    if (!(await confirmDelete(t("team.leave_confirm", { name: list.name })))) return;
    await act(async () => onState(await api.teamLeave(list.id)));
  }

  async function pickFile(name: string, extension: string) {
    const path = await open({ multiple: false, directory: false, filters: [{ name, extensions: [extension] }] });
    if (typeof path === "string") setFile(path);
  }

  /** Fields for a file that opens with a code. */
  const codedFile = (label: string, extension: string, codeLabel: string, groups: number) => (
    <>
      <Field label={label}>
        <span className="flex gap-2">
          <input className={input} autoComplete="off" spellCheck={false} value={file} onChange={(e) => setFile(e.target.value)} />
          <button type="button" className={small} onClick={() => void pickFile(label, extension)}>
            {t("team.pick")}
          </button>
        </span>
      </Field>
      <Field label={codeLabel}>
        <input className={`${input} font-mono uppercase`} autoComplete="off" spellCheck={false} placeholder={Array(groups).fill("XXXX").join("-")} value={code} onChange={(e) => setCode(e.target.value)} />
      </Field>
    </>
  );

  const newCode = (made: string) => (
    <p className="flex items-center justify-center gap-2 rounded-md bg-slate-950 py-3 font-mono text-xl tracking-wider">
      <span data-invite-code className="select-text">
        {made}
      </span>
      <CopyButton text={made} secret />
    </p>
  );

  const messages = (
    <>
      {hostKey && (
        <div className={`space-y-2 rounded-md border p-3 text-xs ${hostKey.err.code === "host_key_changed" ? "border-red-700 bg-red-950/40 text-red-200" : "border-amber-700 bg-amber-950/30 text-amber-200"}`}>
          <p>{t(hostKey.err.code === "host_key_changed" ? "team.trust_changed" : "team.trust_new", { addr: `${hostKey.err.host}:${hostKey.err.port}` })}</p>
          <p className="select-text break-all font-mono">{hostKey.err.fingerprint}</p>
          <button type="button" data-trust className="rounded-md border border-current px-3 py-1 hover:brightness-125" onClick={() => void trust()}>
            {t("team.trust")}
          </button>
        </div>
      )}
      {error && <p className="select-text whitespace-pre-line text-xs text-red-400">{error}</p>}
    </>
  );

  function frame(content: ReactNode, submit?: { label: string; ready: boolean; run: () => void }) {
    return (
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
        <Movable as="form"
          role="dialog"
          aria-label={t("team.title")}
          className="flex max-h-[90vh] w-[36rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            if (submit?.ready && !busy) submit.run();
          }}
        >
          <h2 className="text-base font-semibold">{t(TITLES[view.kind] ?? "team.title")}
            {view.kind === "manage" && ` · ${state.lists.find((list) => list.id === view.id)?.name ?? ""}`}</h2>
          <fieldset disabled={busy} className="-ml-1 -mr-3 min-h-0 flex-1 space-y-3 overflow-y-auto pl-1 pr-3">
            {content}
            {messages}
          </fieldset>
          <div className="flex justify-end gap-2">
            <button type="button" className={plain} disabled={busy} onClick={back}>
              {t(submit ? "common.cancel" : "common.close")}
            </button>
            {submit && (
              <button type="submit" className={primary} disabled={busy || !submit.ready}>
                {submit.label}
              </button>
            )}
          </div>
        </Movable>
      </div>
    );
  }

  const nameField = (
    <Field label={t("team.my_name")} hint={t("team.my_name_hint")}>
      <input className={input} autoComplete="off" value={myName} onChange={(e) => setMyName(e.target.value)} />
    </Field>
  );

  switch (view.kind) {
    case "manage": {
      const list = state.lists.find((one) => one.id === view.id);
      return frame(list ? <TeamManage list={list} revision={state} onState={onState} start={view.tab} onMakeSpare={() => void makeSpare(list)} /> : <p className="text-slate-400">{t("team.none")}</p>);
    }
    case "invited":
      return frame(
        <>
          <p>{t("team.invite_done")}</p>
          {newCode(view.code)}
          <p className="text-xs text-slate-400">{t("team.invite_code_hint")}</p>
        </>,
      );
    case "spare":
      return frame(
        <>
          <p>{t("team.spare_done")}</p>
          {newCode(view.code)}
          <ul className="list-disc space-y-1 pl-5 text-xs text-slate-300">
            <li>{t("team.spare_keep_code")}</li>
            <li>{t("team.spare_keep_file")}</li>
            <li>{t("team.spare_power")}</li>
            <li>{t("team.spare_lost")}</li>
          </ul>
        </>,
      );
    case "takeOver":
      if (!invite)
        return frame(
          <>
            <p className="text-xs text-slate-400">{t("team.spare_use_info")}</p>
            {codedFile(t("team.spare_file"), "rrkey", t("team.spare_code"), 6)}
          </>,
          { label: t("team.spare_open"), ready: !!file.trim() && !!code.trim(), run: () => void openFile(api.teamSpareOpen) },
        );
      return frame(
        <>
          <p className="font-medium">{t("team.found", { name: invite.name })}</p>
          <p className="text-xs text-slate-400">{t(invite.known ? "team.spare_known" : "team.spare_place")}</p>
          {!invite.known && (
            <>
              {form.kind === "folder" && !invite.folder && <p className="text-xs text-amber-400">{t("team.folder_missing")}</p>}
              <PlaceFields form={form} onChange={setForm} />
            </>
          )}
          {!state.myName && (
            <Field label={t("team.my_name")}>
              <input className={input} autoComplete="off" value={myName} onChange={(e) => setMyName(e.target.value)} />
            </Field>
          )}
        </>,
        { label: t(busy ? "team.joining" : "team.spare_take"), ready: (invite.known || placeComplete(form)) && !!(state.myName ?? myName).trim(), run: () => void takeOver() },
      );
    case "tookOver":
      return frame(
        <>
          <p className="font-medium">{t("team.spare_taken", { name: view.list.name })}</p>
          <ul className="list-disc space-y-1 pl-5 text-xs text-slate-300">
            <li>{t("team.spare_old_me")}</li>
            <li>{t("team.spare_still_good")}</li>
          </ul>
          <button type="button" className={small} onClick={() => show({ kind: "manage", id: view.list.id, tab: "people" })}>
            {t("team.spare_people")}
          </button>
        </>,
      );
    case "place":
      return frame(<PlaceFields form={form} onChange={setForm} />, { label: t("team.save"), ready: placeComplete(form), run: () => void move(view.list) });
    case "join":
      if (!invite)
        return frame(
          <>
            {codedFile(t("team.invite_file"), "rrinvite", t("team.code"), 3)}
          </>,
          { label: t("team.open"), ready: !!file.trim() && !!code.trim(), run: () => void openFile(api.teamInviteOpen) },
        );
      return frame(
        <>
          <p className="font-medium">{t("team.found", { name: invite.name })}</p>
          <p className="break-all text-xs text-slate-500">{placeText(invite.location)}</p>
          {invite.known && <p className="text-xs text-amber-400">{t("team.known")}</p>}
          {form.kind === "sftp" ? (
            <StoreLoginFields login={form.login} onChange={(login) => setForm({ ...form, login })} />
          ) : (
            <>
              {!invite.folder && <p className="text-xs text-amber-400">{t("team.folder_missing")}</p>}
              <FolderField value={form.folder} onChange={(folder) => setForm({ ...form, folder })} />
            </>
          )}
          {!state.myName && nameField}
        </>,
        { label: t(busy ? "team.joining" : "team.join_button"), ready: form.kind === "sftp" ? loginComplete(form.login) : !!form.folder.trim(), run: () => void join() },
      );
    case "create": {
      const folders = folderChoices(own, new Set());
      return frame(
        <>
          <Field label={t("team.name")}>
            <input autoFocus className={input} autoComplete="off" value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          {!state.myName && (
            <Field label={t("team.my_name")}>
              <input className={input} autoComplete="off" value={myName} onChange={(e) => setMyName(e.target.value)} />
            </Field>
          )}
          <PlaceFields form={form} onChange={setForm} />
          {folders.length > 0 && (
            <fieldset>
              <legend className="mb-1 text-xs text-slate-400">{t("team.what")}</legend>
              <div className="max-h-44 overflow-y-auto rounded-md border border-slate-800 p-2">
                {folders.map((folder) => (
                  <label key={folder.id} className="flex items-center gap-2 py-0.5">
                    <input
                      type="checkbox"
                      data-copy={folder.id}
                      checked={picked.has(folder.id)}
                      onChange={(e) => {
                        const next = new Set(picked);
                        if (e.target.checked) next.add(folder.id);
                        else next.delete(folder.id);
                        setPicked(next);
                      }}
                    />
                    <span className="truncate">{folder.label}</span>
                  </label>
                ))}
              </div>
              <p className="mt-1 text-xs text-slate-500">{t("team.what_hint")}</p>
            </fieldset>
          )}
        </>,
        {
          label: t(busy ? "team.creating" : "team.create_button"),
          ready: !!name.trim() && !!(state.myName ?? myName).trim() && placeComplete(form),
          run: () => void create(),
        },
      );
    }
    case "lists":
      return frame(
        <>
          <p className="text-xs text-slate-500">{t("team.info")}</p>
          {state.lists.length === 0 && <p className="py-2 text-slate-400">{t("team.none")}</p>}
          {state.lists.map((list) => (
            <section key={list.id} data-team-list={list.id} className="space-y-2 rounded-md border border-slate-800 p-3">
              <div className="flex items-baseline gap-2">
                <h3 className="truncate font-medium">{list.name}</h3>
                <span className="shrink-0 text-xs text-slate-500">
                  {t("team.hosts", { n: list.hosts })} · {t("team.rev", { n: list.rev })}
                </span>
                {list.role !== "reader" && (
                  <span className={`ml-auto shrink-0 rounded px-1.5 text-xs ${list.isAdmin ? "bg-sky-900/60 text-sky-200" : "bg-slate-800 text-slate-300"}`}>
                    {t(list.isAdmin ? "team.you_admin" : list.role === "member" ? "team.you_member" : "team.you_asked")}
                  </span>
                )}
              </div>
              <p className="break-all text-xs text-slate-500">
                {placeText(list.location)}
                {list.account && ` (${list.account})`}
              </p>
              <p className="text-xs text-slate-400">
                {t("team.synced", { age: ageText(list.syncedAt) })}
                {list.savedAt !== null && ` · ${t("team.saved", { at: new Date(list.savedAt * 1000).toLocaleString(getLang()) })}`}
              </p>
              {list.problem && <p className="whitespace-pre-line text-xs text-amber-400">{problemText(list.problem)}</p>}
              <p className="text-xs text-slate-400" title={t("team.code_hint")}>
                {t("team.admins")}:{" "}
                {list.admins.map((admin, i) => (
                  <span key={admin.code}>
                    {i > 0 && ", "}
                    {admin.name} {!admin.spare && <span className="select-text font-mono text-slate-500">{admin.code}</span>}
                  </span>
                ))}
              </p>
              {needsSpare(list) && (
                <p data-needs-spare className="flex items-center gap-2 text-xs text-amber-400">
                  <span className="min-w-0 flex-1">{t("team.spare_wanted")}</span>
                  <button type="button" className={`${small} shrink-0`} onClick={() => void makeSpare(list)}>
                    {t("team.spare_make")}
                  </button>
                </p>
              )}
              {list.role === "asked" && (
                <p className="text-xs text-slate-300">
                  {t("team.your_code")} <span data-my-code className="select-text font-mono text-slate-100">{list.myCode}</span>
                </p>
              )}
              {list.usageLog && <p className="text-xs text-slate-400">{t("shared.usage_note")}</p>}
              {list.noKey && <p className="text-xs text-amber-400">{t("shared.ask_again")}</p>}
              {(list.role === "reader" || list.noKey) && (
                <div className="space-y-2">
                  {!state.myName && nameField}
                  <button type="button" data-ask-join className={small} disabled={!(state.myName ?? myName).trim()} onClick={() => void askJoin(list)}>
                    {t("team.ask_join")}
                  </button>
                </div>
              )}
              <div className="flex flex-wrap gap-2">
                <button type="button" data-manage className={`${small} ${todo(list) > 0 ? "border-amber-600 text-amber-200" : ""}`} onClick={() => show({ kind: "manage", id: list.id })}>
                  {t(list.isAdmin ? "team.manage" : "team.look")}
                  {todo(list) > 0 && ` (${todo(list)})`}
                </button>
                {list.isAdmin && (
                  <button type="button" className={small} onClick={() => void makeInvite(list)}>
                    {t("team.invite")}
                  </button>
                )}
                <button type="button" className={small} onClick={() => show({ kind: "place", list })}>
                  {t("team.change_place")}
                </button>
                <button type="button" className={`${small} text-red-400`} onClick={() => void leave(list)}>
                  {t("team.leave")}
                </button>
              </div>
            </section>
          ))}
          <div className="flex flex-wrap gap-2">
            <button type="button" className={small} onClick={() => show({ kind: "join" })}>
              {t("team.join")}
            </button>
            <button type="button" className={small} onClick={() => show({ kind: "create" })}>
              {t("team.create")}
            </button>
            <button type="button" data-take-over className={small} onClick={() => show({ kind: "takeOver" })}>
              {t("team.spare_use")}
            </button>
            {state.lists.length > 0 && (
              <button type="button" className={`${small} ml-auto`} disabled={refreshing} onClick={onRefresh}>
                {t(refreshing ? "team.refreshing" : "team.refresh")}
              </button>
            )}
          </div>
        </>,
      );
  }
}
