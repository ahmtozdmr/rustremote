import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  api,
  errorText,
  isAppError,
  type Inh,
  type NodeDetail,
  type PasswordChange,
  type Protocol,
  type RdpMode,
  type RdpResolution,
  type SerialLine,
  type Settings,
  type SftpAccess,
  type SshAlgorithms,
  type SshAuth,
  type Tree,
  type WebEngine,
  type TreeNode,
} from "../api";
import { brokenIp } from "../address";
import { loginName } from "../domains";
import { useAdvanced } from "../useAdvanced";
import { NodeIcon } from "../icons";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { jumpChoices } from "../jump";
import { useNativeRdp } from "../platform";
import { DEFAULT_LINE, onNetwork } from "../serial";
import { draftTags, type TagDraft } from "../tags";
import { nodeDiff, type SharedLogin, type TeamLogin, type TeamNode, type TeamState } from "../team";
import JumpInput from "./JumpInput";
import Movable from "./Movable";
import TagInput from "./TagInput";
import { fieldNames, NoteField, TeamLoginField } from "./TeamChange";
import { DeviceKindInput } from "./DeviceKindInput";
import { ColorPicker, IconPicker, InheritSwitch, input, ManagementInput, PROTOCOLS, rdpModes, ResolutionInput, Select, SerialLineInput, SerialPorts, SshAlgorithmsInput, SshAuthInput, Toggle } from "./nodeFields";

/** `edit` an existing node, or `create` a folder / connection under `parent`. */
export type EditorTarget =
  | { mode: "edit"; id: string }
  | { mode: "create"; parent: string | null; isFolder: boolean };

export interface FolderOption {
  id: string | null;
  label: string;
}

/** The node belongs to a list of the team: no personal login, colour or key file. */
export interface TeamEditing {
  list: string;
  /** Propose the change to the administrators instead of making it. */
  propose: boolean;
  /** `id` = the node; `sent` = it was only proposed. */
  onState: (state: TeamState, id: string, sent: boolean) => void;
}

interface Props {
  target: EditorTarget;
  onClose: () => void;
  onSaved: (tree: Tree, id?: string) => void;
  team?: TeamEditing;
  /** `modal` (default) is a dialog; `panel` renders inline under the tree. */
  variant?: "modal" | "panel";
  /** Folder choices for moving an edited node (panel only); omit to hide. */
  folders?: FolderOption[];
  parent?: string | null;
  /** Known panel names, offered as suggestions. */
  panels?: string[];
  /** Tags in use, offered as suggestions. */
  knownTags?: string[];
  /** Panel only: whether Ctrl+S may save (no dialog on top). */
  shortcutsEnabled?: boolean;
  /** Every host, to choose a jump server from. */
  nodes: TreeNode[];
  /** Outdated SSH algorithms are refused in general, so exceptions are offered in basic mode too. */
  modernSshOnly: boolean;
  /** Changes when the tree changes elsewhere: a form without edits is read again. */
  revision?: unknown;
}

/** Row frame: label (and status) on the left, switch on the right, control below. Own values get an accent bar. */
function Row({ label, status, inheriting, onInherit, children }: { label: string; status?: string; inheriting: boolean; onInherit: (inherit: boolean) => void; children: ReactNode }) {
  return (
    <div className={`space-y-1 border-l-2 pl-2 ${inheriting ? "border-transparent" : "border-sky-500"}`}>
      <div className="flex items-center gap-2 text-slate-400">
        <span className="min-w-0 flex-1 truncate" title={label}>
          {label}
          {status && <span className={`ml-1.5 text-[11px] ${inheriting ? "text-slate-500" : "text-sky-400"}`}>{status}</span>}
        </span>
        <InheritSwitch label={label} inheriting={inheriting} onChange={onInherit} />
      </div>
      <fieldset disabled={inheriting} className="min-w-0 [&_:disabled]:opacity-70!">
        {children}
      </fieldset>
    </div>
  );
}

/** One inheritable field: the inherited value is shown greyed out until "Own" is chosen. */
function Field<T>({
  label,
  value,
  inherited,
  fallback,
  onChange,
  children,
}: {
  label: string;
  value: Inh<T>;
  inherited: T;
  fallback: T;
  onChange: (v: Inh<T>) => void;
  children: (v: T, set: (v: T) => void) => ReactNode;
}) {
  const inheriting = value === "inherit";
  const current = inheriting ? inherited : value.value;
  return (
    <Row label={label} inheriting={inheriting} onInherit={(inherit) => onChange(inherit ? "inherit" : { value: inherited ?? fallback })}>
      {children(current ?? fallback, (v) => onChange({ value: v }))}
    </Row>
  );
}

/** What the saved connection logs in with, and why a domain login does not apply. */
function LoginNote({ login }: { login: NonNullable<NodeDetail["login"]> }) {
  const { source, miss, choices } = login;
  const from =
    source?.kind === "folder" || source?.kind === "domain" || source?.kind === "device"
      ? t(source.kind === "folder" ? "login.folder" : source.kind === "domain" ? "login.domain" : "login.device", { name: source.name })
      : t(source ? (source.kind === "own" ? "login.own" : "login.defaults") : "login.none");
  const name = loginName(login);
  return (
    <div className="space-y-0.5 pl-2.5 text-[11px] text-slate-500">
      <p>
        {t("login.uses")} {name && <span className="font-mono text-slate-300">{name}</span>} {name && "· "}
        <span className={source?.kind === "domain" || source?.kind === "device" ? "text-emerald-400" : "text-slate-300"}>{from}</span>
      </p>
      {choices.length > 0 && (
        <p className="text-amber-400">{t(name ? "login.device_other" : "login.device_choose", { users: choices.map((user) => user || t("devices.no_user")).join(", ") })}</p>
      )}
      {miss && <p className="text-amber-400">{t(miss.kind === "noEntry" ? "login.no_entry" : "login.other_user", { domain: miss.domain })}</p>}
    </div>
  );
}

export default function NodeEditor({ target, nodes, onClose, onSaved, team, variant = "modal", folders, parent = null, panels = [], knownTags = [], shortcutsEnabled = true, modernSshOnly, revision }: Props) {
  useLang();
  const nativeRdp = useNativeRdp();
  const advanced = useAdvanced();
  /** Every field, although basic mode is on. */
  const [allFields, setAllFields] = useState(false);
  const panel = variant === "panel";
  const panelListId = useId();
  const formRef = useRef<HTMLFormElement>(null);
  const [folder, setFolder] = useState<string | null>(parent);
  const [dirty, setDirty] = useState(false);
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const pwRef = useRef<HTMLInputElement>(null);
  const [pwInherit, setPwInherit] = useState(true);
  const [savedAt, setSavedAt] = useState(0);
  const [detail, setDetail] = useState<NodeDetail | null>(null);
  const [s, setS] = useState<Settings | null>(null);
  const [name, setName] = useState("");
  const [host, setHost] = useState("");
  const [port, setPort] = useState("");
  const [description, setDescription] = useState("");
  const [icon, setIcon] = useState<string | null>(null);
  const [iconsOpen, setIconsOpen] = useState(false);
  const [tags, setTags] = useState<TagDraft>({ tags: [], text: "" });
  /** Only then are they saved: the tree's menu may have changed them meanwhile. */
  const [tagsChanged, setTagsChanged] = useState(false);
  const [password, setPassword] = useState<PasswordChange>({ action: "keep" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** Of a node in a team list: what is not in the form of personal ones. */
  const [shared, setShared] = useState<{ before: TeamNode | null; folderLogin: TeamLogin; domains: string[]; shared: SharedLogin[] } | null>(null);
  const [login, setLogin] = useState<TeamLogin | null>(null);
  const [note, setNote] = useState("");

  // Ctrl+S saves the inline panel.
  useEffect(() => {
    if (!panel || !shortcutsEnabled) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        formRef.current?.requestSubmit();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [panel, shortcutsEnabled]);

  // Runs again after a save (the tree changes), so the password state is always the stored one.
  useEffect(() => {
    let dropped = false;
    const load = team ? loadShared(team.list) : target.mode === "edit" ? api.nodeGet(target.id) : api.nodeTemplate(target.parent, target.isFolder);
    load
      .then((d) => {
        // Never throw away what the user has typed meanwhile.
        if (dropped || dirtyRef.current) return;
        setDetail(d);
        setPwInherit(d.settings.credential === "inherit");
        setPassword({ action: "keep" });
        setS(d.settings);
        setName(d.name);
        setHost(d.host);
        setPort(d.port ? String(d.port) : "");
        setDescription(d.description);
        setIcon(d.icon);
        setTags({ tags: d.tags, text: "" });
        setTagsChanged(false);
      })
      .catch((err) => !dropped && setError(errorText(err)));
    return () => {
      dropped = true;
    };
  }, [target, revision]);

  async function loadShared(list: string): Promise<NodeDetail> {
    const got = target.mode === "edit" ? await api.teamNodeGet(list, target.id, null, false) : await api.teamNodeGet(list, null, target.parent, target.isFolder);
    if (!dirtyRef.current) {
      setShared(got);
      setLogin(got.login);
    }
    return got.detail;
  }

  if (!detail || !s) {
    if (panel) return <p className="p-3 text-xs text-slate-500">{error ?? t("app.loading")}</p>;
    return (
      <Overlay onClose={onClose}>
        <p className="text-sm text-slate-400">{error ?? t("app.loading")}</p>
      </Overlay>
    );
  }

  const inh = detail.inherited;
  const set = <K extends keyof Settings>(key: K) => (v: Settings[K]) => {
    setS({ ...s, [key]: v });
    setDirty(true);
  };
  const protocol = s.protocol === "inherit" ? inh.protocol : s.protocol.value;
  const isFolder = detail.isFolder;
  const show = (...ps: Protocol[]) => isFolder || ps.includes(protocol);

  const full = advanced || allFields;
  /** Fields only for advanced mode: in basic mode those that this entry has a value of its own for. */
  const used = (...keys: (keyof Settings)[]) => full || keys.some((key) => (detail.settings[key] ?? "inherit") !== "inherit");
  /** The same for a folder, whose form has the fields of every protocol. */
  const own = (key: keyof Settings) => !isFolder || used(key);
  const management = !s.management || s.management === "inherit" ? inh.management : s.management.value;
  const certificate = (
    <Field label={t("editor.certificate")} value={s.web_ignore_cert_errors} inherited={inh.web_ignore_cert_errors} fallback={false} onChange={set("web_ignore_cert_errors")}>
      {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.ignore_cert")} />}
    </Field>
  );

  const serialLine = (
    <Field<SerialLine> label={t("serial.line")} value={s.serial_line ?? "inherit"} inherited={inh.serial_line ?? DEFAULT_LINE} fallback={DEFAULT_LINE} onChange={set("serial_line")}>
      {(v, setV) => <SerialLineInput value={v} onChange={setV} />}
    </Field>
  );

  /** Save a node of a team list, or propose it. */
  const badIp = !isFolder && protocol !== "serial" && brokenIp(host);

  async function saveShared(at: TeamEditing, form: { name: string; port: number | null }) {
    const id = target.mode === "edit" ? target.id : null;
    try {
      const saved = await api.teamNodeSave({
        list: at.list,
        id,
        parent: folder,
        isFolder: target.mode === "create" && target.isFolder,
        before: shared?.before ?? null,
        form: { ...form, host, description, settings: s!, icon, tags: draftTags(tags), login },
        note: at.propose ? note : null,
      });
      at.onState(saved.state, saved.id, at.propose);
      onClose();
    } catch (err) {
      if (!id || !isAppError(err) || err.code !== "team_changed") throw err;
      // What somebody else has made of it counts as seen from now on.
      const now = await api.teamNodeGet(at.list, id, null, false);
      const where = { oldFolder: shared?.before?.parent ?? "", newFolder: now.before?.parent ?? "" };
      const fields = nodeDiff({ old: shared?.before ?? null, new: now.before, ...where });
      setShared(now);
      throw new Error(`${errorText(err)}\n${t("team.changed_meanwhile", { fields: fieldNames(fields) })}`);
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!s) return;
    setBusy(true);
    setError(null);
    try {
      const parsedPort = port.trim() && protocol !== "serial" ? Number(port) : null;
      if (parsedPort !== null && (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535)) {
        throw new Error(t("editor.port_range"));
      }
      // An address from before this check does not keep the rest from being saved.
      if (badIp && (target.mode === "create" || host.trim() !== detail?.host)) throw new Error(t("error.bad_ip"));
      if (team) return await saveShared(team, { name: name.trim() || host.trim(), port: parsedPort });
      if (!pwInherit && detail?.settings.credential === "inherit" && password.action === "keep") {
        throw new Error(t("editor.pw_missing"));
      }
      const form = { name: name.trim() || host.trim(), host, port: parsedPort, description, settings: s, password, icon, tags: tagsChanged ? draftTags(tags) : undefined };
      if (target.mode === "edit") {
        let tree = await api.nodeUpdate(target.id, form);
        if (folders && folder !== parent) tree = await api.move(target.id, folder, null);
        onSaved(tree);
        setDirty(false);
        setPassword({ action: "keep" });
        setSavedAt(Date.now());
      } else {
        const created = await api.nodeCreate(target.parent, target.isFolder, form);
        onSaved(created.tree, created.id);
      }
      if (!panel) onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  const title =
    target.mode === "edit"
      ? t(isFolder ? "editor.edit_folder" : "editor.edit_connection")
      : isFolder
        ? t("palette.new_folder")
        : t("palette.new_conn");

  const markDirty = <T,>(fn: (v: T) => void) => (v: T) => {
    fn(v);
    setDirty(true);
  };

  const form = (
      <form
        ref={formRef}
        onSubmit={submit}
        className={panel ? "flex h-full min-h-0 flex-col text-xs" : "flex max-h-[88vh] w-[34rem] flex-col text-sm"}
      >
        {panel ? (
          <div className="flex items-center gap-2 border-b border-slate-800 px-2 py-1">
            <NodeIcon icon={icon} protocol={protocol} isFolder={isFolder} className="text-slate-300" />
            <span className="truncate font-semibold">{detail.name}</span>
            <span className="ml-auto shrink-0 text-[10px] text-slate-500">
              {dirty ? t("editor.unsaved") : savedAt ? t("editor.saved") : ""}
            </span>
            <button
              type="submit"
              title={t("editor.save_title")}
              disabled={busy || !dirty || (!isFolder && !host.trim()) || (isFolder && !name.trim())}
              className="shrink-0 rounded bg-sky-700 px-2 py-0.5 text-white hover:bg-sky-600 disabled:opacity-40"
            >
              {t("common.save")}
            </button>
          </div>
        ) : (
          <h2 className="mb-3 text-base font-semibold">{team ? `${title} · ${t(team.propose ? "team.proposal" : "team.badge")}` : title}</h2>
        )}
        <div className={panel ? "min-h-0 flex-1 space-y-2 overflow-y-auto p-2" : "space-y-3 overflow-y-auto pr-1"}>
          <label className="block space-y-1">
            <span className="text-slate-400">{t("editor.name")}</span>
            <input className={input} value={name} onChange={(e) => markDirty(setName)(e.target.value)} autoFocus={isFolder && !panel} />
          </label>

          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <span className="text-slate-400">{t("editor.icon")}</span>
              <button
                type="button"
                onClick={() => setIconsOpen((v) => !v)}
                className="flex items-center gap-1.5 rounded border border-slate-700 px-2 py-0.5 hover:border-slate-500"
                title={t("editor.pick_icon")}
              >
                <NodeIcon icon={icon} protocol={protocol} isFolder={isFolder} size={16} />
                <span className="text-slate-400">{icon ?? t("editor.default")}</span>
              </button>
            </div>
            {iconsOpen && (
              <IconPicker
                value={icon}
                onChange={(name) => {
                  markDirty(setIcon)(name);
                  setIconsOpen(false);
                }}
              />
            )}
          </div>

          {(full || knownTags.length > 0 || detail.tags.length > 0) && <div className="space-y-1">
            <span className="text-slate-400">{t("tags.label")}</span>
            <TagInput
              value={tags}
              known={knownTags}
              inherited={detail.inheritedTags}
              onChange={(next) => {
                setTagsChanged(true);
                markDirty(setTags)(next);
              }}
            />
          </div>}

          {folders && (
            <label className="block space-y-1">
              <span className="text-slate-400">{t("editor.folder")}</span>
              <select
                className={input}
                value={folder ?? ""}
                onChange={(e) => markDirty(setFolder)(e.target.value || null)}
              >
                {folders.map((f) => (
                  <option key={f.id ?? ""} value={f.id ?? ""}>
                    {f.label}
                  </option>
                ))}
              </select>
            </label>
          )}

          {!isFolder && (
            <>
              <div className="flex gap-3">
                <label className="block flex-1 space-y-1">
                  <span className="text-slate-400">{t(protocol === "web" ? "editor.url" : protocol === "serial" ? "editor.serial_port" : "editor.host")}</span>
                  <input
                    className={`peer ${input}`}
                    value={host}
                    onChange={(e) => markDirty(setHost)(e.target.value)}
                    placeholder={protocol === "web" ? "https://10.0.0.1:8443" : protocol === "serial" ? "COM3" : "10.0.0.5"}
                    autoFocus={!panel}
                    aria-invalid={badIp}
                  />
                  {badIp && <span className="block text-xs text-red-400 peer-focus:hidden" data-bad-ip>{t("error.bad_ip")}</span>}
                </label>
                {protocol !== "web" && protocol !== "serial" && (
                  <label className="block w-28 space-y-1">
                    <span className="text-slate-400">{t("editor.port")}</span>
                    <input className={input} value={port} onChange={(e) => markDirty(setPort)(e.target.value)} placeholder={t("editor.default")} />
                  </label>
                )}
              </div>
              {protocol === "serial" && <SerialPorts value={host} onPick={markDirty(setHost)} />}
              <label className="block space-y-1">
                <span className="text-slate-400">{t("editor.description")}</span>
                <input className={input} value={description} onChange={(e) => markDirty(setDescription)(e.target.value)} />
              </label>
            </>
          )}

          <div className="space-y-3 rounded-lg border border-slate-800 p-3">
            <p className="text-xs font-semibold uppercase tracking-wide text-slate-300">
              {isFolder ? t("editor.folder_settings") : t("settings.title")}
            </p>
            <Field<Protocol> label={t("editor.protocol")} value={s.protocol} inherited={inh.protocol} fallback="ssh" onChange={set("protocol")}>
              {(v, setV) => <Select value={v} options={v === "telnet" ? ["telnet", ...PROTOCOLS] : PROTOCOLS} onChange={setV} />}
            </Field>
            {!isFolder && protocol === "serial" && serialLine}

            {used("panel") && (
              <Field<string | null> label={t("editor.panel")} value={s.panel} inherited={inh.panel} fallback={""} onChange={set("panel")}>
                {(v, setV) => (
                  <input
                    className={input}
                    list={panelListId}
                    value={v ?? ""}
                    placeholder={t("editor.panel_placeholder")}
                    onChange={(e) => setV(e.target.value.trim() ? e.target.value : null)}
                  />
                )}
              </Field>
            )}
            <datalist id={panelListId}>
              {panels.map((p) => (
                <option key={p} value={p} />
              ))}
            </datalist>

            {(isFolder || onNetwork(protocol)) && used("jump") && (
              <Field<string | null> label={t("jump.label")} value={s.jump ?? "inherit"} inherited={inh.jump ?? null} fallback={null} onChange={set("jump")}>
                {(v, setV) => (
                  <>
                    <JumpInput value={v} nodes={nodes} choices={jumpChoices(nodes, isFolder || target.mode === "create" ? null : target.id, team?.list)} onChange={setV} />
                    <p className="mt-1 text-xs text-slate-500">{t(isFolder ? "jump.hint_folder" : "jump.hint")}</p>
                  </>
                )}
              </Field>
            )}

            {team && shared && <TeamLoginField value={login} inherited={shared.folderLogin} domains={shared.domains} logins={shared.shared} onChange={markDirty(setLogin)} />}

            {!team && (
              <Field<string | null> label={t("color.label")} value={s.color ?? "inherit"} inherited={inh.color ?? null} fallback={null} onChange={set("color")}>
                {(v, setV) => <ColorPicker value={v} onChange={setV} />}
              </Field>
            )}

            {!team && show("ssh", "sftp", "telnet", "rdp", "vnc", "web") && (
              <Field<string | null> label={t("editor.username")} value={s.username} inherited={inh.username} fallback={""} onChange={set("username")}>
                {(v, setV) => <input className={input} value={v ?? ""} placeholder={t("editor.empty")} onChange={(e) => setV(e.target.value || null)} />}
              </Field>
            )}

            {!team && show("ssh", "sftp", "rdp", "vnc", "web") && (
              <Row
                label={t("opt.password")}
                status={t(
                  pwInherit
                    ? detail.login?.source?.kind === "domain"
                      ? "editor.pw_domain"
                      : detail.login?.source?.kind === "device"
                      ? "editor.pw_device"
                      : inh.credential
                      ? "editor.pw_inherited"
                      : "editor.pw_none"
                    : detail.credentialState === "own"
                      ? isFolder
                        ? "editor.pw_saved_folder"
                        : "editor.pw_saved"
                      : "editor.pw_unsaved",
                )}
                inheriting={pwInherit}
                onInherit={(inherit) => {
                  setPwInherit(inherit);
                  // Going back to "inherit" removes the stored password on save.
                  markDirty(setPassword)(inherit && detail.settings.credential !== "inherit" ? { action: "clear" } : { action: "keep" });
                  if (!inherit) window.setTimeout(() => pwRef.current?.focus());
                }}
              >
                <input
                  ref={pwRef}
                  type="password"
                  autoComplete="new-password"
                  className={input}
                  placeholder={
                    pwInherit
                      ? inh.credential
                        ? "••••••••"
                        : t("editor.empty")
                      : detail.credentialState === "own"
                        ? `•••••••• (${t("editor.pw_change")})`
                        : t("editor.pw_type")
                  }
                  value={password.action === "set" ? password.value : ""}
                  onChange={(e) => markDirty(setPassword)(e.target.value ? { action: "set", value: e.target.value } : { action: "keep" })}
                />
              </Row>
            )}
            {detail.login && (protocol === "rdp" || detail.login.source?.kind === "device" || detail.login.choices.length > 0) && <LoginNote login={detail.login} />}

            {!team && show("rdp") && (
              <Field<string | null> label={t("editor.domain")} value={s.domain} inherited={inh.domain} fallback={""} onChange={set("domain")}>
                {(v, setV) => <input className={input} value={v ?? ""} placeholder={t("editor.empty")} onChange={(e) => setV(e.target.value || null)} />}
              </Field>
            )}

            {show("ssh", "sftp") && (
              <>
                {!team && (
                  <Field<SshAuth> label={t("editor.ssh_auth")} value={s.ssh_auth} inherited={inh.ssh_auth} fallback="password" onChange={set("ssh_auth")}>
                    {(v, setV) => <SshAuthInput value={v} onChange={setV} />}
                  </Field>
                )}
                {show("ssh") && used("sftp_access") && (
                  <Field<SftpAccess> label="SFTP" value={s.sftp_access} inherited={inh.sftp_access} fallback="auto" onChange={set("sftp_access")}>
                    {(v, setV) => (
                      <>
                        <Select<SftpAccess> value={v} options={["auto", "on", "off"]} onChange={setV} />
                        <p className="mt-1 text-xs text-slate-500">{t("editor.sftp_access_hint")}</p>
                      </>
                    )}
                  </Field>
                )}
                {(modernSshOnly || used("ssh_algorithms")) && (
                  <Field<SshAlgorithms> label={t("editor.ssh_algorithms")} value={s.ssh_algorithms ?? "inherit"} inherited={inh.ssh_algorithms ?? "general"} fallback="general" onChange={set("ssh_algorithms")}>
                    {(v, setV) => <SshAlgorithmsInput value={v} onChange={setV} />}
                  </Field>
                )}
                {used("auto_open_sftp") && (
                  <Field label={t("editor.auto_sftp")} value={s.auto_open_sftp} inherited={inh.auto_open_sftp} fallback={false} onChange={set("auto_open_sftp")}>
                    {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.auto_sftp_toggle")} />}
                  </Field>
                )}
                {used("device_kind") && (
                  <div className="space-y-1 border-l-2 border-transparent pl-2">
                    <span className="block text-slate-400">{t("kind.label")}</span>
                    <DeviceKindInput value={s.device_kind ?? "inherit"} inherited={inh.device_kind ?? null} onChange={set("device_kind")} />
                    <p className="mt-1 text-xs text-slate-500">{t(isFolder ? "kind.hint_folder" : "kind.hint")}</p>
                  </div>
                )}
                {used("management") && (
                  <Field<string | null> label={t("management.menu")} value={s.management ?? "inherit"} inherited={inh.management ?? null} fallback={null} onChange={set("management")}>
                    {(v, setV) => (
                      <>
                        <ManagementInput value={v} onChange={setV} none />
                        <p className="mt-1 text-xs text-slate-500">{t("management.hint")}</p>
                      </>
                    )}
                  </Field>
                )}
                {!isFolder && management && used("management", "web_ignore_cert_errors") && certificate}
              </>
            )}

            {show("rdp") && (
              <>
                {used("rdp_mode") && (
                  <Field<RdpMode> label={t("editor.rdp_mode")} value={s.rdp_mode} inherited={inh.rdp_mode} fallback="embedded" onChange={set("rdp_mode")}>
                    {(v, setV) => <Select<RdpMode> value={v} options={rdpModes(nativeRdp, v)} onChange={setV} />}
                  </Field>
                )}
                {own("rdp_resolution") && (
                  <Field<RdpResolution> label={t("editor.resolution")} value={s.rdp_resolution} inherited={inh.rdp_resolution} fallback="fit_to_window" onChange={set("rdp_resolution")}>
                    {(v, setV) => <ResolutionInput value={v} onChange={setV} />}
                  </Field>
                )}
                {used("rdp_no_nla") && (
                  <Field label={t("editor.rdp_security")} value={s.rdp_no_nla ?? "inherit"} inherited={inh.rdp_no_nla ?? false} fallback={false} onChange={set("rdp_no_nla")}>
                    {(v, setV) => <Toggle value={!v} onChange={(on) => setV(!on)} text={t("editor.nla")} />}
                  </Field>
                )}
                {own("rdp_no_sound") && (
                  <Field label={t("editor.rdp_sound")} value={s.rdp_no_sound ?? "inherit"} inherited={inh.rdp_no_sound ?? false} fallback={false} onChange={set("rdp_no_sound")}>
                    {(v, setV) => <Toggle value={!v} onChange={(on) => setV(!on)} text={t("editor.rdp_sound_toggle")} />}
                  </Field>
                )}
                {used("rdp_no_clipboard") && (
                  <Field label={t("editor.rdp_clipboard")} value={s.rdp_no_clipboard ?? "inherit"} inherited={inh.rdp_no_clipboard ?? false} fallback={false} onChange={set("rdp_no_clipboard")}>
                    {(v, setV) => <Toggle value={!v} onChange={(on) => setV(!on)} text={t("editor.rdp_clipboard_toggle")} />}
                  </Field>
                )}
              </>
            )}

            {isFolder && used("serial_line") && serialLine}

            {show("vnc") && own("vnc_view_only") && (
              <Field label={t("editor.vnc")} value={s.vnc_view_only} inherited={inh.vnc_view_only} fallback={false} onChange={set("vnc_view_only")}>
                {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.view_only")} />}
              </Field>
            )}
            {show("vnc") && used("vnc_no_clipboard") && (
              <Field label={t("editor.vnc_clipboard")} value={s.vnc_no_clipboard ?? "inherit"} inherited={inh.vnc_no_clipboard ?? false} fallback={false} onChange={set("vnc_no_clipboard")}>
                {(v, setV) => <Toggle value={!v} onChange={(on) => setV(!on)} text={t("editor.rdp_clipboard_toggle")} />}
              </Field>
            )}

            {show("web") && (
              <>
                {used("web_engine") && (
                  <Field<WebEngine> label={t("editor.web_engine")} value={s.web_engine} inherited={inh.web_engine} fallback="embedded_web_view" onChange={set("web_engine")}>
                    {(v, setV) => <Select<WebEngine> value={v} options={["embedded_web_view", "external_chrome"]} onChange={setV} />}
                  </Field>
                )}
                {own("web_ignore_cert_errors") && certificate}
                {own("web_auto_login") && (
                  <Field label={t("editor.auto_login")} value={s.web_auto_login} inherited={inh.web_auto_login} fallback={false} onChange={set("web_auto_login")}>
                    {(v, setV) => (
                      <>
                        <Toggle value={v} onChange={setV} text={t("editor.auto_login_toggle")} />
                        {v && /^\s*http:/i.test(host) && <p className="mt-1 text-xs text-amber-400">{t("editor.auto_login_http")}</p>}
                      </>
                    )}
                  </Field>
                )}
              </>
            )}
          </div>
          {!full && (
            <button type="button" data-all-fields className="w-full rounded-md border border-slate-800 px-3 py-1.5 text-left text-slate-400 hover:bg-slate-800" onClick={() => setAllFields(true)}>
              {t("mode.more_fields")}
            </button>
          )}
          {team?.propose && <NoteField value={note} onChange={markDirty(setNote)} />}
        </div>
        {error && <p className={panel ? "px-2 pb-1 text-red-400" : "mt-2 max-w-prose whitespace-pre-line text-red-400"}>{error}</p>}
        {!panel && (
        <div className="mt-3 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="rounded-md px-3 py-1.5 hover:bg-slate-800">
            {t("common.cancel_btn")}
          </button>
          <button
            type="submit"
            disabled={busy || (!isFolder && !host.trim()) || (isFolder && !name.trim())}
            className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50"
          >
            {t(team?.propose ? "team.send_proposal" : "common.save")}
          </button>
        </div>
        )}
      </form>
  );
  /** Esc must not throw away typed values without asking. */
  async function closeOrAsk() {
    if (dirty) {
      const ok = await ask(t("editor.discard"), { title: "RustRemote", kind: "warning", okLabel: t("common.close"), cancelLabel: t("common.cancel") });
      if (!ok) return;
    }
    onClose();
  }

  return panel ? form : <Overlay onClose={() => void closeOrAsk()}>{form}</Overlay>;
}

function Overlay({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable className="rounded-xl border border-slate-700 bg-slate-900 p-6">{children}</Movable>
    </div>
  );
}
