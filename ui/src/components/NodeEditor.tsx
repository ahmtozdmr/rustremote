import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ask, open } from "@tauri-apps/plugin-dialog";
import {
  api,
  errorText,
  type Inh,
  type NodeDetail,
  type PasswordChange,
  type Protocol,
  type RdpMode,
  type RdpResolution,
  type Settings,
  type SftpAccess,
  type SshAuth,
  type Tree,
  type WebEngine,
} from "../api";
import { loginName } from "../domains";
import { ICON_GROUPS, Icon, NodeIcon } from "../icons";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { useNativeRdp } from "../platform";

/** `edit` an existing node, or `create` a folder / connection under `parent`. */
export type EditorTarget =
  | { mode: "edit"; id: string }
  | { mode: "create"; parent: string | null; isFolder: boolean };

export interface FolderOption {
  id: string | null;
  label: string;
}

interface Props {
  target: EditorTarget;
  onClose: () => void;
  onSaved: (tree: Tree, id?: string) => void;
  /** `modal` (default) is a dialog; `panel` renders inline under the tree. */
  variant?: "modal" | "panel";
  /** Folder choices for moving an edited node (panel only); omit to hide. */
  folders?: FolderOption[];
  parent?: string | null;
  /** Known panel names, offered as suggestions. */
  panels?: string[];
  /** Panel only: whether Ctrl+S may save (no dialog on top). */
  shortcutsEnabled?: boolean;
  /** Changes when the tree changes elsewhere: a form without edits is read again. */
  revision?: unknown;
}

const input =
  "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500 disabled:opacity-50";

/** The Windows RDP control is offered where it exists, and shown where it is already chosen. */
export function rdpModes(nativeRdp: boolean, current: RdpMode): RdpMode[] {
  return nativeRdp || current === "embedded_native" ? ["embedded", "embedded_native", "external_mstsc"] : ["embedded", "external_mstsc"];
}

const PROTOCOLS: Protocol[] = ["ssh", "sftp", "rdp", "vnc", "web"];

const LABELS: Record<string, string> = {
  ssh: "SSH", sftp: "SFTP", telnet: "editor.telnet", rdp: "RDP", vnc: "VNC", web: "Web",
  password: "opt.password", agent: "SSH agent", private_key: "opt.private_key",
  embedded: "opt.embedded", external_mstsc: "Windows mstsc.exe", embedded_native: "opt.embedded_native",
  auto: "opt.auto", on: "opt.on", off: "opt.off",
  fit_to_window: "res.fit", fullscreen: "res.fullscreen", fixed: "opt.fixed",
  embedded_web_view: "opt.embedded_web_view", external_chrome: "opt.external_chrome",
};

/** "Inherit | Own" switch at the right edge of every inheritable row. */
function InheritSwitch({ label, inheriting, onChange }: { label: string; inheriting: boolean; onChange: (inherit: boolean) => void }) {
  const button = (inherit: boolean, text: string) => (
    <button
      type="button"
      aria-pressed={inheriting === inherit}
      onClick={() => inheriting !== inherit && onChange(inherit)}
      className={`px-2 py-0.5 ${
        inheriting !== inherit ? "text-slate-500 hover:text-slate-200" : inherit ? "bg-slate-700 text-slate-100" : "bg-sky-700 text-white"
      }`}
    >
      {text}
    </button>
  );
  return (
    <div role="group" aria-label={label} className="flex shrink-0 overflow-hidden rounded border border-slate-700 text-[11px] leading-4">
      {button(true, t("editor.inherit"))}
      {button(false, t("editor.own"))}
    </div>
  );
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
      <fieldset disabled={inheriting} className={`min-w-0 ${inheriting ? "opacity-50" : ""}`}>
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

function Select<T extends string>({ value, options, onChange }: { value: T; options: T[]; onChange: (v: T) => void }) {
  return (
    <select className={input} value={value} onChange={(e) => onChange(e.target.value as T)}>
      {options.map((o) => (
        <option key={o} value={o}>
          {t(LABELS[o] ?? o)}
        </option>
      ))}
    </select>
  );
}

function Toggle({ value, onChange, text }: { value: boolean; onChange: (v: boolean) => void; text: string }) {
  return (
    <label className="flex items-center gap-2">
      <input type="checkbox" checked={value} onChange={(e) => onChange(e.target.checked)} />
      {text}
    </label>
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

function authKind(a: SshAuth): "password" | "agent" | "private_key" {
  return typeof a === "string" ? a : "private_key";
}

function resKind(r: RdpResolution): "fit_to_window" | "fullscreen" | "fixed" {
  return typeof r === "string" ? r : "fixed";
}

export default function NodeEditor({ target, onClose, onSaved, variant = "modal", folders, parent = null, panels = [], shortcutsEnabled = true, revision }: Props) {
  useLang();
  const nativeRdp = useNativeRdp();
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
  const [password, setPassword] = useState<PasswordChange>({ action: "keep" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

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
    const load =
      target.mode === "edit" ? api.nodeGet(target.id) : api.nodeTemplate(target.parent, target.isFolder);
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
      })
      .catch((err) => !dropped && setError(errorText(err)));
    return () => {
      dropped = true;
    };
  }, [target, revision]);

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

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!s) return;
    setBusy(true);
    setError(null);
    try {
      const parsedPort = port.trim() ? Number(port) : null;
      if (parsedPort !== null && (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535)) {
        throw new Error(t("editor.port_range"));
      }
      if (!pwInherit && detail?.settings.credential === "inherit" && password.action === "keep") {
        throw new Error(t("editor.pw_missing"));
      }
      const form = { name: name.trim() || host.trim(), host, port: parsedPort, description, settings: s, password, icon };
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
          <h2 className="mb-3 text-base font-semibold">{title}</h2>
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
              <div className="space-y-1.5 rounded border border-slate-800 bg-slate-900 p-2">
                <button
                  type="button"
                  className={`rounded px-2 py-0.5 text-[11px] ${icon === null ? "bg-sky-800 text-white" : "text-slate-400 hover:bg-slate-800"}`}
                  onClick={() => {
                    markDirty(setIcon)(null);
                    setIconsOpen(false);
                  }}
                >
                  {t("editor.default_icon")}
                </button>
                {ICON_GROUPS.map((g) => (
                  <div key={g.labelKey}>
                    <p className="text-[10px] text-slate-500">{t(g.labelKey)}</p>
                    <div className="flex flex-wrap gap-1">
                      {g.names.map((n) => (
                        <button
                          key={n}
                          type="button"
                          title={n}
                          onClick={() => {
                            markDirty(setIcon)(n);
                            setIconsOpen(false);
                          }}
                          className={`rounded p-1 ${icon === n ? "bg-sky-800 text-white" : "text-slate-300 hover:bg-slate-800"}`}
                        >
                          <Icon name={n} size={18} />
                        </button>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>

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
                  <span className="text-slate-400">{t(protocol === "web" ? "editor.url" : "editor.host")}</span>
                  <input
                    className={input}
                    value={host}
                    onChange={(e) => markDirty(setHost)(e.target.value)}
                    placeholder={protocol === "web" ? "https://10.0.0.1:8443" : "10.0.0.5"}
                    autoFocus={!panel}
                  />
                </label>
                {protocol !== "web" && (
                  <label className="block w-28 space-y-1">
                    <span className="text-slate-400">{t("editor.port")}</span>
                    <input className={input} value={port} onChange={(e) => markDirty(setPort)(e.target.value)} placeholder={t("editor.default")} />
                  </label>
                )}
              </div>
              <label className="block space-y-1">
                <span className="text-slate-400">{t("editor.description")}</span>
                <input className={input} value={description} onChange={(e) => markDirty(setDescription)(e.target.value)} />
              </label>
            </>
          )}

          <div className="space-y-3 rounded-lg border border-slate-800 p-3">
            <p className="text-xs uppercase tracking-wide text-slate-500">
              {isFolder ? t("editor.folder_settings") : t("settings.title")}
            </p>
            <Field<Protocol> label={t("editor.protocol")} value={s.protocol} inherited={inh.protocol} fallback="ssh" onChange={set("protocol")}>
              {(v, setV) => <Select value={v} options={v === "telnet" ? ["telnet", ...PROTOCOLS] : PROTOCOLS} onChange={setV} />}
            </Field>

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
            <datalist id={panelListId}>
              {panels.map((p) => (
                <option key={p} value={p} />
              ))}
            </datalist>

            {show("ssh", "sftp", "telnet", "rdp", "vnc", "web") && (
              <Field<string | null> label={t("editor.username")} value={s.username} inherited={inh.username} fallback={""} onChange={set("username")}>
                {(v, setV) => <input className={input} value={v ?? ""} placeholder={t("editor.empty")} onChange={(e) => setV(e.target.value || null)} />}
              </Field>
            )}

            {show("ssh", "sftp", "rdp", "vnc", "web") && (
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

            {show("rdp") && (
              <Field<string | null> label={t("editor.domain")} value={s.domain} inherited={inh.domain} fallback={""} onChange={set("domain")}>
                {(v, setV) => <input className={input} value={v ?? ""} placeholder={t("editor.empty")} onChange={(e) => setV(e.target.value || null)} />}
              </Field>
            )}

            {show("ssh", "sftp") && (
              <>
                <Field<SshAuth> label={t("editor.ssh_auth")} value={s.ssh_auth} inherited={inh.ssh_auth} fallback="password" onChange={set("ssh_auth")}>
                  {(v, setV) => (
                    <div className="space-y-2">
                      <Select
                        value={authKind(v)}
                        options={["password", "private_key"]}
                        onChange={(k) => setV(k === "private_key" ? { private_key: { path: "" } } : k)}
                      />
                      {typeof v === "object" && (
                        <div className="flex gap-2">
                          <input
                            className={input}
                            placeholder="C:\\Users\\...\\.ssh\\id_ed25519"
                            value={v.private_key.path}
                            onChange={(e) => setV({ private_key: { path: e.target.value } })}
                          />
                          <button
                            type="button"
                            className="shrink-0 rounded-md px-2 hover:bg-slate-800"
                            onClick={async () => {
                              const picked = await open({ multiple: false, directory: false });
                              if (typeof picked === "string") setV({ private_key: { path: picked } });
                            }}
                          >
                            {t("editor.pick")}
                          </button>
                        </div>
                      )}
                      {typeof v === "object" && (
                        <p className="text-xs text-slate-500">{t("editor.key_passphrase")}</p>
                      )}
                    </div>
                  )}
                </Field>
                {show("ssh") && (
                  <Field<SftpAccess> label="SFTP" value={s.sftp_access} inherited={inh.sftp_access} fallback="auto" onChange={set("sftp_access")}>
                    {(v, setV) => (
                      <>
                        <Select<SftpAccess> value={v} options={["auto", "on", "off"]} onChange={setV} />
                        <p className="mt-1 text-xs text-slate-500">{t("editor.sftp_access_hint")}</p>
                      </>
                    )}
                  </Field>
                )}
                <Field label={t("editor.auto_sftp")} value={s.auto_open_sftp} inherited={inh.auto_open_sftp} fallback={false} onChange={set("auto_open_sftp")}>
                  {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.auto_sftp_toggle")} />}
                </Field>
              </>
            )}

            {show("rdp") && (
              <>
                <Field<RdpMode> label={t("editor.rdp_mode")} value={s.rdp_mode} inherited={inh.rdp_mode} fallback="embedded" onChange={set("rdp_mode")}>
                  {(v, setV) => <Select<RdpMode> value={v} options={rdpModes(nativeRdp, v)} onChange={setV} />}
                </Field>
                <Field<RdpResolution> label={t("editor.resolution")} value={s.rdp_resolution} inherited={inh.rdp_resolution} fallback="fit_to_window" onChange={set("rdp_resolution")}>
                  {(v, setV) => (
                    <div className="flex gap-2">
                      <Select
                        value={resKind(v)}
                        options={["fit_to_window", "fullscreen", "fixed"]}
                        onChange={(k) => setV(k === "fixed" ? { fixed: { width: 1920, height: 1080 } } : k)}
                      />
                      {typeof v === "object" && (
                        <>
                          <input className={`${input} w-24`} value={v.fixed.width} onChange={(e) => setV({ fixed: { ...v.fixed, width: Number(e.target.value) || 0 } })} />
                          <input className={`${input} w-24`} value={v.fixed.height} onChange={(e) => setV({ fixed: { ...v.fixed, height: Number(e.target.value) || 0 } })} />
                        </>
                      )}
                    </div>
                  )}
                </Field>
                <Field label={t("editor.rdp_security")} value={s.rdp_no_nla ?? "inherit"} inherited={inh.rdp_no_nla ?? false} fallback={false} onChange={set("rdp_no_nla")}>
                  {(v, setV) => <Toggle value={!v} onChange={(on) => setV(!on)} text={t("editor.nla")} />}
                </Field>
              </>
            )}

            {show("vnc") && (
              <Field label={t("editor.vnc")} value={s.vnc_view_only} inherited={inh.vnc_view_only} fallback={false} onChange={set("vnc_view_only")}>
                {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.view_only")} />}
              </Field>
            )}

            {show("web") && (
              <>
                <Field<WebEngine> label={t("editor.web_engine")} value={s.web_engine} inherited={inh.web_engine} fallback="embedded_web_view" onChange={set("web_engine")}>
                  {(v, setV) => <Select<WebEngine> value={v} options={["embedded_web_view", "external_chrome"]} onChange={setV} />}
                </Field>
                <Field label={t("editor.certificate")} value={s.web_ignore_cert_errors} inherited={inh.web_ignore_cert_errors} fallback={false} onChange={set("web_ignore_cert_errors")}>
                  {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.ignore_cert")} />}
                </Field>
                <Field label={t("editor.auto_login")} value={s.web_auto_login} inherited={inh.web_auto_login} fallback={false} onChange={set("web_auto_login")}>
                  {(v, setV) => <Toggle value={v} onChange={setV} text={t("editor.auto_login_toggle")} />}
                </Field>
              </>
            )}
          </div>
        </div>
        {error && <p className={panel ? "px-2 pb-1 text-red-400" : "mt-2 text-red-400"}>{error}</p>}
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
            {t("common.save")}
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
      <div className="rounded-xl border border-slate-700 bg-slate-900 p-6">{children}</div>
    </div>
  );
}
