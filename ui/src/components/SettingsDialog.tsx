import { useEffect, useMemo, useRef, useState } from "react";
import type { ITheme } from "@xterm/xterm";
import { useNativeRdp } from "../platform";
import { hiddenSettings } from "../advanced";
import { useConfigList } from "../configListStore";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { colourFor, type Kind } from "../highlight";
import { LOCALES, localeTitle, t, useLang } from "../i18n";
import { isBeta, runMode } from "../runMode";
import { THEMES, resolveTerminalTheme, resolveTheme, themeName } from "../themes";
import { useLook } from "../useLook";
import CopyButton from "./CopyButton";
import Movable from "./Movable";
import LookPicker from "./LookPicker";
import { ask, open } from "@tauri-apps/plugin-dialog";
import AboutPanel from "./AboutPanel";
import HelpPanel from "./HelpPanel";
import FontPicker from "./FontPicker";
import HelloSection from "./HelloSection";
import LogLimits from "./LogLimits";
import BackupSection from "./BackupSection";
import DefaultLoginUpdate from "./DefaultLoginUpdate";
import DevicePasswords from "./DevicePasswords";
import DomainCredentials from "./DomainCredentials";
import PackSwitches from "./PackSwitches";
import { Check, input, Row } from "./settingsForm";
import {
  api,
  DEFAULT_SETTINGS,
  errorText,
  type AppInfo,
  type AppSettings,
  type AutoBackupStatus,
  type LoginCarrier,
  type OverwritePolicy,
  type RdpMode,
  type RdpResolution,
  type Settings,
  type Tree,
  type UpdateInfo,
  type VaultStatus,
} from "../api";
import { SPEEDS, speedText } from "../sftpSpeed";

interface Props {
  settings: AppSettings;
  tree: Tree;
  /** Message for the main window once the dialog is closed. */
  onNotice: (text: string) => void;
  onSaved: (settings: AppSettings) => void;
  onTree: (tree: Tree) => void;
  /** Master password was set or removed. */
  onVault: (status: VaultStatus) => void;
  /** A manual check found a newer release. */
  onUpdate: (update: UpdateInfo) => void;
  /** Section to start with. */
  start?: Section;
  /** This person is administrator of a team list. */
  teamAdmin: boolean;
  /** There is a team list, or nobody knows: the team lists are offered whatever is set. */
  teamInUse: boolean;
  /** Look and theme picked but not saved yet; null = back to the stored ones. */
  onPreview: (picked: Pick<AppSettings["general"], "look" | "theme"> | null) => void;
  /** Show the backup of device configurations. */
  onConfig: () => void;
  onClose: () => void;
}

export type Section = "general" | "look" | "credentials" | "devices" | "terminal" | "commands" | "logging" | "sftp" | "smb" | "display" | "security" | "backup" | "help" | "about";

/** What each RDP mode is good for, in the order of the list. */
const RDP_MODE_NOTES = [
  ["embedded", "rdp.mode.embedded", "settings.rdp_mode.about.embedded"],
  ["external_mstsc", "rdp.mode.mstsc", "settings.rdp_mode.about.mstsc"],
  ["embedded_native", "rdp.mode.native", "settings.rdp_mode.about.native"],
] as const;

const SECTIONS: [Section, string][] = [
  ["general", "settings.section.general"],
  ["look", "settings.section.look"],
  ["credentials", "settings.section.credentials"],
  ["devices", "settings.section.devices"],
  ["terminal", "settings.section.terminal"],
  ["commands", "command.title"],
  ["logging", "settings.section.logging"],
  ["sftp", "settings.section.sftp"],
  ["smb", "settings.section.smb"],
  ["display", "settings.section.display"],
  ["security", "settings.section.security"],
  ["backup", "settings.section.backup"],
  ["help", "settings.section.help"],
  ["about", "settings.section.about"],
];

/** Every theme as <option>s, grouped into dark and light. */
function ThemeOptions() {
  return (["dark", "light"] as const).map((mode) => (
    <optgroup key={mode} label={t(`theme.group_${mode}`)}>
      {THEMES.filter((d) => d.mode === mode).map((d) => (
        <option key={d.id} value={d.id}>
          {themeName(d)}
        </option>
      ))}
    </optgroup>
  ));
}

/** Sample terminal lines in the given colours. */
function TerminalPreview({ theme, fontFamily, fontSize }: { theme: ITheme; fontFamily: string; fontSize: number }) {
  const colour = (kind: Kind) => ({ color: colourFor(kind, theme) });
  return (
    <div
      className="my-3 overflow-hidden whitespace-pre rounded-md border border-slate-700 p-3"
      style={{ fontFamily: fontFamily || "monospace", fontSize, background: theme.background, color: theme.foreground }}
    >
      <div>
        <span style={colour("prompt")}>user@host:~$</span> <span style={colour("command")}>ping</span>{" "}
        <span style={colour("option")}>-c 1</span> <span style={colour("address")}>10.0.0.1</span>
      </div>
      <div>
        eth0 <span style={colour("ok")}>up</span>, eth1 <span style={colour("error")}>down</span>, <span style={colour("warning")}>warning</span>
      </div>
    </div>
  );
}

/** Value of an inheritable tree-default field (root defaults are normally concrete). */
function inhValue<T>(field: "inherit" | { value: T }, fallback: T): T {
  return field === "inherit" ? fallback : field.value;
}

export default function SettingsDialog({ settings, tree, onNotice, onSaved, onTree, onVault, onUpdate, start = "general", teamAdmin, teamInUse, onPreview, onConfig, onClose }: Props) {
  useLang();
  const lookInUse = useLook();
  const [section, setSection] = useState<Section>(start);
  const [draft, setDraft] = useState<AppSettings>(settings);
  const { look, theme } = draft.general;
  useEffect(() => onPreview({ look, theme }), [look, theme, onPreview]);
  useEffect(() => () => onPreview(null), [onPreview]);
  const systemLight = window.matchMedia("(prefers-color-scheme: light)").matches;
  const terminalTheme = resolveTerminalTheme(draft.terminal.theme, resolveTheme(draft.general.theme, systemLight));
  /** Not answered yet = everything, as for whoever used the app before. */
  const nativeRdp = useNativeRdp();
  const advanced = draft.general.advanced ?? true;
  // By the stored settings and, for logs, by what is being switched on: a row does not vanish under the mouse when it gets its default back.
  const { ssh_auto_log } = draft.logging;
  const hidden = useMemo(() => {
    if (advanced) return new Set<string>();
    const logging = { ...settings.logging, ssh_auto_log: settings.logging.ssh_auto_log || ssh_auto_log };
    return hiddenSettings({ ...settings, logging }, DEFAULT_SETTINGS);
  }, [advanced, settings, ssh_auto_log]);
  const show = (key: string) => !hidden.has(key);
  /** Lists with entries are in use, so basic mode shows them; also when they cannot be read. */
  const [lists, setLists] = useState({ devices: false, domains: false });
  useEffect(() => {
    const seen = (list: keyof typeof lists) => (used: boolean) => setLists((now) => ({ ...now, [list]: used }));
    void api.deviceLogins().then(({ entries }) => entries.length > 0, () => true).then(seen("devices"));
    void api.domainCredentials().then((found) => found.length > 0, () => true).then(seen("domains"));
  }, []);
  const configList = useConfigList();
  const sections = SECTIONS.filter(([id]) => id === section || (id === "devices" ? advanced || lists.devices : id !== "commands" || show("commands.packs")));
  /** The open section has more in advanced mode. */
  const more = !advanced && (section === "credentials" ? !lists.domains : section === "backup" ? !configList?.enabled : [...hidden].some((key) => key.startsWith(`${section}.`)));
  const [defaults, setDefaults] = useState<Settings | null>(null);
  const [rdpMode, setRdpMode] = useState<RdpMode>("embedded");
  // Default credentials (tree defaults): hosts with an empty user / domain / password use these.
  const [defUser, setDefUser] = useState("");
  const [defDomain, setDefDomain] = useState("");
  const [defPwStored, setDefPwStored] = useState(false);
  const [defPwTyped, setDefPwTyped] = useState(false);
  // The field is gone while another section is open; what was typed is not.
  const defPw = useRef("");
  const [resolution, setResolution] = useState<RdpResolution>("fit_to_window");
  const [shareClipboard, setShareClipboard] = useState(true);
  const [webCert, setWebCert] = useState(false);
  const [webLogin, setWebLogin] = useState(false);
  /** What the last save stored; the note about it goes with the next change. */
  const [savedForm, setSavedForm] = useState<string | null>(null);
  const [saves, setSaves] = useState(0);
  const [shareVnc, setShareVnc] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  /** Hosts that store the old default login; asked about before anything is saved. */
  const [carriers, setCarriers] = useState<LoginCarrier[] | null>(null);
  const [pw, setPw] = useState({ old: "", next: "", again: "" });
  const [pwMsg, setPwMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [hasRecovery, setHasRecovery] = useState(false);
  const [passwordless, setPasswordless] = useState(false);
  /** `null` until it is known. */
  const [hostsEncrypted, setHostsEncrypted] = useState<boolean | null>(null);
  const [encryptError, setEncryptError] = useState<string | null>(null);
  const [removePw, setRemovePw] = useState("");
  const [recoveryCode, setRecoveryCode] = useState<string | null>(null);
  /** The key is from a version up to 0.3.4 and should be renewed. */
  const [oldRecovery, setOldRecovery] = useState(false);
  const [recoveryPw, setRecoveryPw] = useState("");
  const [recoveryError, setRecoveryError] = useState<string | null>(null);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [backup, setBackup] = useState<AutoBackupStatus | null>(null);

  useEffect(() => {
    api
      .autoBackupStatus()
      .then(setBackup)
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    api
      .appInfo()
      .then(setInfo)
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    api
      .vaultStatus()
      .then((st) => {
        setHasRecovery(st.recovery);
        setOldRecovery(st.recoveryOld);
        setPasswordless(st.passwordless);
        setHostsEncrypted(st.hostsEncrypted);
      })
      .catch(() => undefined);
  }, []);

  async function createRecovery() {
    setRecoveryError(null);
    if (hasRecovery) {
      const ok = await ask(t("settings.recovery.renew_confirm"), {
        title: t("settings.recovery.title"),
        kind: "warning",
        okLabel: t("common.renew"),
        cancelLabel: t("common.cancel"),
      });
      if (!ok) return;
    }
    try {
      setRecoveryCode(await api.vaultRecoveryCreate(recoveryPw));
      setRecoveryPw("");
      setHasRecovery(true);
      setOldRecovery(false);
    } catch (err) {
      const code = (err as { code?: string }).code;
      setRecoveryError(code === "wrong_password" ? t("settings.pw.wrong") : errorText(err));
    }
  }

  useEffect(() => {
    api
      .defaultsGet()
      .then((d) => {
        setDefaults(d);
        setRdpMode(inhValue(d.rdp_mode, "embedded"));
        setDefUser(inhValue(d.username, null) ?? "");
        setDefDomain(inhValue(d.domain, null) ?? "");
        setDefPwStored(inhValue(d.credential, null) !== null);
        setResolution(inhValue(d.rdp_resolution, "fit_to_window"));
        setShareClipboard(!inhValue(d.rdp_no_clipboard ?? "inherit", false));
        setWebCert(inhValue(d.web_ignore_cert_errors, false));
        setWebLogin(inhValue(d.web_auto_login, false));
        setShareVnc(!inhValue(d.vnc_no_clipboard ?? "inherit", false));
      })
      .catch((err) => setError(errorText(err)));
  }, []);

  useLayer(ESC.dialog, onClose);

  const form = JSON.stringify([draft, rdpMode, resolution, shareClipboard, shareVnc, webCert, webLogin, defUser.trim(), defDomain.trim(), defPwTyped]);
  /** Something here is not stored yet. */
  const changed =
    JSON.stringify(draft) !== JSON.stringify(settings) ||
    defPwTyped ||
    (!!defaults &&
      ((inhValue(defaults.username, null) ?? "") !== defUser.trim() ||
        (inhValue(defaults.domain, null) ?? "") !== defDomain.trim() ||
        treeDefaultsChanged(defaults)));

  /** The defaults for hosts that are set here, besides the login. */
  function treeDefaultsChanged(d: Settings): boolean {
    return (
      inhValue(d.rdp_mode, "embedded") !== rdpMode ||
      JSON.stringify(inhValue(d.rdp_resolution, "fit_to_window")) !== JSON.stringify(resolution) ||
      inhValue(d.rdp_no_clipboard ?? "inherit", false) === shareClipboard ||
      inhValue(d.vnc_no_clipboard ?? "inherit", false) === shareVnc ||
      inhValue(d.web_ignore_cert_errors, false) !== webCert ||
      inhValue(d.web_auto_login, false) !== webLogin
    );
  }

  function patch<K extends keyof AppSettings>(key: K, value: Partial<AppSettings[K]>) {
    setDraft((d) => ({ ...d, [key]: { ...d[key], ...value } }));
  }

  /** `update`: hosts and folders that get the new default login too; undefined = not asked yet. */
  async function save(update?: string[]) {
    if (draft.backup.enabled && backup && !backup.hasPassword) {
      setSection("backup");
      setError(t("backup.need_password"));
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const typed = defPw.current;
      const login = { username: defUser.trim() || null, domain: defDomain.trim() || null, password: typed || null };
      const loginChanged =
        !!defaults && (!!typed || (inhValue(defaults.username, null) ?? "") !== defUser.trim() || (inhValue(defaults.domain, null) ?? "") !== defDomain.trim());
      if (loginChanged && !update) {
        const found = await api.defaultsLoginCarriers(login);
        if (found.length > 0) {
          setCarriers(found);
          return;
        }
      }
      const stored = await api.updateSettings(draft);
      if (loginChanged) {
        const saved = await api.defaultsLoginSave(login, update ?? []);
        onTree(saved.tree);
        if (saved.updated > 0) onNotice(t("deflogin.done", { n: saved.updated }));
      }
      if (defaults && treeDefaultsChanged(defaults)) {
        onTree(
          await api.defaultsSet({
            ...defaults,
            rdp_mode: { value: rdpMode },
            rdp_resolution: { value: resolution },
            rdp_no_clipboard: { value: !shareClipboard },
            vnc_no_clipboard: { value: !shareVnc },
            web_ignore_cert_errors: { value: webCert },
            web_auto_login: { value: webLogin },
            username: { value: defUser.trim() || null },
            domain: { value: defDomain.trim() || null },
          }),
        );
      }
      // The window stays open for the next setting, on what is stored now.
      defPw.current = "";
      onSaved(stored);
      setCarriers(null);
      const next = await api.defaultsGet();
      setDefaults(next);
      setDraft(stored);
      setDefPwStored(inhValue(next.credential, null) !== null);
      setDefPwTyped(false);
      setSaves((n) => n + 1);
      setSavedForm(JSON.stringify([stored, rdpMode, resolution, shareClipboard, shareVnc, webCert, webLogin, defUser.trim(), defDomain.trim(), false]));
    } catch (err) {
      setCarriers(null);
      setError(errorText(err));
    } finally {
      setSaving(false);
    }
  }

  /** The recovery key ends with the master password; a text for whoever had one. */
  function recoveryEnded(): string {
    setHasRecovery(false);
    setOldRecovery(false);
    setRecoveryCode(null);
    return hasRecovery ? t("settings.recovery.ended") : "";
  }

  async function changePassword() {
    setPwMsg(null);
    if (pw.next.length < 8) return setPwMsg({ ok: false, text: t("settings.pw.too_short") });
    if (pw.next !== pw.again) return setPwMsg({ ok: false, text: t("settings.pw.mismatch") });
    try {
      await api.changePassword(pw.old, pw.next);
      setPw({ old: "", next: "", again: "" });
      setPwMsg({ ok: true, text: [t("settings.pw.changed"), recoveryEnded()].join(" ").trim() });
    } catch (err) {
      const code = (err as { code?: string }).code;
      setPwMsg({ ok: false, text: code === "wrong_password" ? t("settings.pw.wrong") : errorText(err) });
    }
  }

  async function encryptHosts() {
    setEncryptError(null);
    const sure = await ask(`${t("encrypt_hosts.info")}\n\n${t("encrypt_hosts.warning")}`, { title: t("encrypt_hosts.title"), kind: "warning", okLabel: t("encrypt_hosts.now"), cancelLabel: t("common.cancel") });
    if (!sure) return;
    try {
      const st = await api.vaultEncryptHosts();
      setHostsEncrypted(st.hostsEncrypted);
      onVault(st);
    } catch (err) {
      setEncryptError(errorText(err));
    }
  }

  async function removePassword() {
    setPwMsg(null);
    const sure = await ask(
      t("settings.passwordless.confirm"),
      { title: t("settings.passwordless.title"), kind: "warning", okLabel: t("common.remove"), cancelLabel: t("common.cancel") },
    );
    if (!sure) return;
    try {
      const st = await api.vaultRemovePassword(removePw);
      setHostsEncrypted(st.hostsEncrypted);
      setRemovePw("");
      setPasswordless(st.passwordless);
      onVault(st);
      recoveryEnded();
      setPwMsg({ ok: true, text: t("settings.passwordless.done") });
    } catch (err) {
      const code = (err as { code?: string }).code;
      setPwMsg({ ok: false, text: code === "wrong_password" ? t("settings.pw.wrong") : errorText(err) });
    }
  }

  async function setNewPassword() {
    setPwMsg(null);
    if (pw.next.length < 8) return setPwMsg({ ok: false, text: t("settings.pw.too_short") });
    if (pw.next !== pw.again) return setPwMsg({ ok: false, text: t("settings.pw.mismatch") });
    try {
      const st = await api.vaultSetPassword(pw.next);
      setHostsEncrypted(st.hostsEncrypted);
      onVault(st);
      setPw({ old: "", next: "", again: "" });
      setPasswordless(st.passwordless);
      recoveryEnded();
      setPwMsg({ ok: true, text: t("settings.pw.set_done") });
    } catch (err) {
      setPwMsg({ ok: false, text: errorText(err) });
    }
  }

  /** Hosts may log in with another entry now. */
  function reloadTree() {
    void api
      .treeLoad()
      .then(onTree)
      .catch((err) => setError(errorText(err)));
  }

  const fixed = typeof resolution === "object" ? resolution.fixed : null;

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable className="flex h-[36rem] max-h-[95vh] w-[52rem] max-w-[95vw] flex-col rounded-xl border border-slate-700 bg-slate-900 text-sm">
        <div className="flex min-h-0 flex-1">
          <nav className="w-44 shrink-0 overflow-y-auto border-r border-slate-800 p-3">
            <h2 className="mb-2 px-2 text-base font-semibold">{t("settings.title")}</h2>
            <div role="radiogroup" aria-label={t("mode.label")} title={t("mode.hint")} data-app-mode className="mb-3 grid grid-cols-2 gap-0.5 rounded-md bg-slate-800 p-0.5 text-center text-xs">
              {[false, true].map((on) => (
                <label key={String(on)} className={`cursor-pointer rounded px-1 py-1 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-sky-400 ${on === advanced ? "bg-sky-700 text-white" : "text-slate-400 hover:text-slate-200"}`}>
                  <input type="radio" name="mode" className="sr-only" checked={on === advanced} onChange={() => patch("general", { advanced: on })} />
                  {t(on ? "mode.advanced" : "mode.basic")}
                </label>
              ))}
            </div>
            {sections.map(([id, label]) => (
              <button
                key={id}
                className={`block w-full rounded-md px-2 py-1.5 text-left ${section === id ? "bg-sky-900/60 text-sky-200" : "hover:bg-slate-800"}`}
                onClick={() => setSection(id)}
              >
                {t(label)}
              </button>
            ))}
          </nav>
          <div className="min-w-0 flex-1 overflow-y-auto p-5">
            {section === "general" && (
              <>
                <Row label={t("settings.language")}>
                  <select
                    className={input}
                    value={draft.general.language ?? ""}
                    onChange={(e) => patch("general", { language: e.target.value || null })}
                  >
                    {Object.entries(LOCALES).map(([code, l]) => (
                      <option key={code} value={code}>
                        {localeTitle(l)}
                      </option>
                    ))}
                  </select>
                </Row>
                {show("general.tab_show_protocol") && (
                  <Row label={t("settings.tab_protocol")} hint={t("settings.tab_protocol.hint")}>
                    <Check checked={draft.general.tab_show_protocol} onChange={(v) => patch("general", { tab_show_protocol: v })} />
                  </Row>
                )}
                <Row label={t("settings.startup_animation")} hint={t("settings.startup_animation.hint")}>
                  <Check checked={draft.general.startup_animation} onChange={(v) => patch("general", { startup_animation: v })} />
                </Row>
                <Row label={t("settings.startup_sound")} hint={t("settings.startup_sound.hint")}>
                  <Check checked={draft.general.startup_sound && draft.general.startup_animation} disabled={!draft.general.startup_animation} onChange={(v) => patch("general", { startup_sound: v })} />
                </Row>
                <Row label={t("settings.restore")} hint={t("settings.restore.hint")}>
                  <Check checked={draft.general.restore_sessions} onChange={(v) => patch("general", { restore_sessions: v })} />
                </Row>
                {show("general.single_instance") && (
                  <Row label={t("settings.single_instance")} hint={t("settings.single_instance.hint")}>
                    <Check checked={draft.general.single_instance} onChange={(v) => patch("general", { single_instance: v })} />
                  </Row>
                )}
                <Row label={t("settings.confirm_close")} hint={t("settings.confirm_close.hint")}>
                  <Check checked={draft.general.confirm_on_close} onChange={(v) => patch("general", { confirm_on_close: v })} />
                </Row>
                {show("general.host_check_auto") && (
                  <Row label={t("settings.host_status")} hint={t("settings.host_status.hint")}>
                    <Check checked={draft.general.host_check_auto} onChange={(v) => patch("general", { host_check_auto: v })} />
                  </Row>
                )}
                {show("general.host_status_interval_secs") && (
                  <Row label={t("settings.host_interval")} hint={t("settings.host_interval.hint")}>
                    <select
                      className={input}
                      disabled={!draft.general.host_check_auto}
                      value={draft.general.host_status_interval_secs}
                      onChange={(e) => patch("general", { host_status_interval_secs: Number(e.target.value) })}
                    >
                      <option value={30}>{t("settings.seconds", { n: 30 })}</option>
                      <option value={60}>{t("settings.seconds", { n: 60 })}</option>
                      <option value={120}>{t("settings.seconds", { n: 120 })}</option>
                      <option value={0}>{t("settings.manual_only")}</option>
                    </select>
                  </Row>
                )}
                <Row label={t("settings.web_cert")} hint={t("settings.web_cert.hint")}>
                  <Check checked={webCert} disabled={!defaults} onChange={setWebCert} />
                </Row>
                <Row label={t("settings.web_login")} hint={t("settings.web_login.hint")}>
                  <Check checked={webLogin} disabled={!defaults} onChange={setWebLogin} />
                </Row>
                {webCert && webLogin && <p className="text-xs text-amber-400">{t("settings.web_both.risk")}</p>}
                <Row label={t("settings.team_lists")} hint={t(teamInUse ? "settings.team_lists.in_use" : "settings.team_lists.hint")}>
                  <Check checked={teamInUse || draft.general.team_lists} disabled={teamInUse} onChange={(v) => patch("general", { team_lists: v })} />
                </Row>
                <Row label={t("settings.check_updates")} hint={t(info?.store ? "settings.check_updates.store_hint" : "settings.check_updates.hint")}>
                  <Check checked={draft.general.check_updates_on_startup} onChange={(v) => patch("general", { check_updates_on_startup: v })} />
                </Row>
                {info && !info.store && (show("general.beta_updates") || isBeta(info.version)) && (
                  <Row
                    label={t("settings.beta_updates")}
                    hint={isBeta(info.version) && !draft.general.beta_updates ? t("settings.beta_updates.leaving", { version: info.version }) : t("settings.beta_updates.hint")}
                  >
                    <Check checked={draft.general.beta_updates} onChange={(v) => patch("general", { beta_updates: v })} />
                  </Row>
                )}
                {info && (
                  <p className="mt-4 border-t border-slate-800 pt-3 text-xs text-slate-500">
                    {t("settings.run_mode")} <span className="text-slate-300">{runMode(info)}</span>
                    {" · "}v{info.version}
                    <br />
                    {t("settings.data_dir")} <span className="select-all font-mono text-slate-400">{info.dataDir}</span>
                  </p>
                )}
              </>
            )}
            {section === "look" && (
              <LookPicker look={lookInUse.id} onLook={(id) => patch("general", { look: id })} theme={theme} onTheme={(id) => patch("general", { theme: id })} />
            )}
            {section === "credentials" && (
              <>
                <p className="mb-4 text-xs text-slate-500">{t("settings.cred.info")}</p>
                <Row label={t("settings.cred.user")}>
                  <input className={input} value={defUser} disabled={!defaults} onChange={(e) => setDefUser(e.target.value)} />
                </Row>
                <Row label={t("settings.cred.domain")}>
                  <input className={input} value={defDomain} disabled={!defaults} onChange={(e) => setDefDomain(e.target.value)} />
                </Row>
                <Row label={t("settings.cred.password")} hint={defPwStored ? t("settings.cred.password.stored") : t("settings.cred.password.none")}>
                  <input
                    // A saved password does not stay in the field.
                    key={saves}
                    defaultValue={defPw.current}
                    type="password"
                    autoComplete="off"
                    className={input}
                    disabled={!defaults}
                    placeholder={defPwStored ? "••••••••" : ""}
                    onChange={(e) => {
                      defPw.current = e.target.value;
                      setDefPwTyped(e.target.value.length > 0);
                    }}
                  />
                  {defPwStored && !defPwTyped && (
                    <button
                      type="button"
                      className="shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800"
                      onClick={async () => {
                        try {
                          onTree(await api.defaultsSetPassword(null));
                          setDefPwStored(false);
                        } catch (err) {
                          setError(errorText(err));
                        }
                      }}
                    >
                      {t("common.remove")}
                    </button>
                  )}
                </Row>
                {(advanced || lists.domains) && <DomainCredentials onChanged={reloadTree} />}
              </>
            )}
            {section === "devices" && <DevicePasswords onChanged={reloadTree} onSecurity={() => setSection("security")} />}
            {section === "terminal" && (
              <>
                <Row label={t("settings.terminal_theme")} hint={t("settings.terminal_theme.hint")}>
                  <select
                    className={input}
                    value={THEMES.some((d) => d.id === draft.terminal.theme) ? draft.terminal.theme : ""}
                    onChange={(e) => patch("terminal", { theme: e.target.value })}
                  >
                    <option value="">{t("settings.terminal_theme.app")}</option>
                    <ThemeOptions />
                  </select>
                </Row>
                <Row label={t("settings.font")} hint={t("settings.font.hint")}>
                  <FontPicker value={draft.terminal.font_family} onChange={(font_family) => patch("terminal", { font_family })} />
                </Row>
                <Row label={t("settings.font_size")} hint={t("settings.font_size.hint")}>
                  <input
                    type="number"
                    min={8}
                    max={32}
                    className={`${input} w-24`}
                    value={draft.terminal.font_size}
                    onChange={(e) => patch("terminal", { font_size: Number(e.target.value) })}
                  />
                </Row>
                <TerminalPreview
                  theme={terminalTheme.terminal}
                  fontFamily={draft.terminal.font_family}
                  fontSize={draft.terminal.font_size}
                />
                {show("terminal.scrollback") && (
                  <Row label={t("settings.scrollback")} hint="100–100.000">
                    <input
                      type="number"
                      min={100}
                      max={100000}
                      step={500}
                      className={`${input} w-32`}
                      value={draft.terminal.scrollback}
                      onChange={(e) => patch("terminal", { scrollback: Number(e.target.value) })}
                    />
                  </Row>
                )}
                <Row label={t("settings.right_click_paste")}>
                  <Check checked={draft.terminal.right_click_paste} onChange={(v) => patch("terminal", { right_click_paste: v })} />
                </Row>
                {show("terminal.paste_confirm") && (
                  <Row label={t("settings.paste_confirm")} hint={t("settings.paste_confirm.hint")}>
                    <select className={input} value={draft.terminal.paste_confirm} onChange={(e) => patch("terminal", { paste_confirm: e.target.value as AppSettings["terminal"]["paste_confirm"] })}>
                      <option value="always">{t("settings.paste_confirm.always")}</option>
                      <option value="devices">{t("settings.paste_confirm.devices")}</option>
                      <option value="never">{t("settings.paste_confirm.never")}</option>
                    </select>
                  </Row>
                )}
                {show("terminal.unsaved_warning") && (
                  <Row label={t("settings.unsaved_warning")} hint={t("settings.unsaved_warning.hint")}>
                    <Check checked={draft.terminal.unsaved_warning} onChange={(v) => patch("terminal", { unsaved_warning: v })} />
                  </Row>
                )}
                <Row label={t("settings.copy_on_select")}>
                  <Check checked={draft.terminal.copy_on_select} onChange={(v) => patch("terminal", { copy_on_select: v })} />
                </Row>
                {show("terminal.highlight") && (
                  <Row label={t("settings.highlight")} hint={t("settings.highlight.hint")}>
                    <Check checked={draft.terminal.highlight} onChange={(v) => patch("terminal", { highlight: v })} />
                  </Row>
                )}
              </>
            )}
            {section === "commands" && (
              <div className="space-y-3">
                <p className="text-xs leading-relaxed text-slate-400">{t("pack.text")}</p>
                <PackSwitches choices={draft.commands.packs} onChange={(packs) => patch("commands", { packs })} />
              </div>
            )}
            {section === "logging" && (
              <>
                <Row label={t("settings.log.auto")} hint={t("settings.log.auto.hint")}>
                  <Check checked={draft.logging.ssh_auto_log} onChange={(v) => patch("logging", { ssh_auto_log: v })} />
                </Row>
                <Row label={t("settings.log.dir")} hint={t("settings.log.dir.hint")}>
                  <input
                    className={input}
                    value={draft.logging.dir ?? ""}
                    placeholder={info ? `${info.dataDir}${info.dataDir.includes("\\") ? "\\" : "/"}logs` : "logs"}
                    onChange={(e) => patch("logging", { dir: e.target.value || null })}
                  />
                  <button
                    type="button"
                    className="shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800"
                    onClick={async () => {
                      const dir = await open({ directory: true, multiple: false, defaultPath: draft.logging.dir ?? undefined });
                      if (typeof dir === "string") patch("logging", { dir });
                    }}
                  >
                    {t("common.browse")}
                  </button>
                </Row>
                {show("logging.strip_ansi") && (
                  <Row label={t("settings.log.strip")} hint={t("settings.log.strip.hint")}>
                    <Check checked={draft.logging.strip_ansi} onChange={(v) => patch("logging", { strip_ansi: v })} />
                  </Row>
                )}
                {show("logging.timestamps") && (
                  <Row label={t("settings.log.timestamps")} hint={t("settings.log.timestamps.hint")}>
                    <Check
                      checked={draft.logging.strip_ansi && draft.logging.timestamps}
                      disabled={!draft.logging.strip_ansi}
                      onChange={(v) => patch("logging", { timestamps: v })}
                    />
                  </Row>
                )}
                {show("logging.max_total_mb") && <LogLimits settings={draft} onChange={(limits) => patch("logging", limits)} />}
              </>
            )}
            {section === "smb" && info && !info.smbShares && <p className="text-slate-400">{t("settings.smb.windows_only")}</p>}
            {section === "smb" && info?.smbShares && (
              <>
                <Row label={t("settings.smb.enabled")} hint={t("settings.smb.enabled.hint")}>
                  <Check checked={draft.smb.enabled} onChange={(v) => patch("smb", { enabled: v })} />
                </Row>
                {show("smb.require_encryption") && (
                  <Row label={t("settings.smb.encryption")} hint={t("settings.smb.encryption.hint")}>
                    <Check checked={draft.smb.require_encryption} disabled={!draft.smb.enabled} onChange={(v) => patch("smb", { require_encryption: v })} />
                  </Row>
                )}
                <p className="mt-3 border-t border-slate-800 pt-3 text-xs text-slate-500">{t("settings.smb.note")}</p>
              </>
            )}
            {section === "sftp" && (
              <>
                <Row label={t("settings.local_dir")} hint={t("settings.local_dir.hint")}>
                  <input
                    className={input}
                    value={draft.sftp.default_local_dir ?? ""}
                    placeholder={t("settings.system_default")}
                    onChange={(e) => patch("sftp", { default_local_dir: e.target.value || null })}
                  />
                  <button
                    type="button"
                    className="shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800"
                    onClick={async () => {
                      const dir = await open({ directory: true, multiple: false, defaultPath: draft.sftp.default_local_dir ?? undefined });
                      if (typeof dir === "string") patch("sftp", { default_local_dir: dir });
                    }}
                  >
                    {t("common.browse")}
                  </button>
                </Row>
                <Row label={t("settings.show_hidden")} hint={t("settings.show_hidden.hint")}>
                  <Check checked={draft.sftp.show_hidden} onChange={(v) => patch("sftp", { show_hidden: v })} />
                </Row>
                <Row label={t("settings.overwrite")} hint={t("settings.overwrite.hint")}>
                  <select
                    className={input}
                    value={draft.sftp.overwrite}
                    onChange={(e) => patch("sftp", { overwrite: e.target.value as OverwritePolicy })}
                  >
                    <option value="ask">{t("settings.overwrite.ask")}</option>
                    <option value="overwrite">{t("settings.overwrite.overwrite")}</option>
                    <option value="skip">{t("settings.overwrite.skip")}</option>
                  </select>
                </Row>
                <Row label={t("settings.sftp_speed")} hint={t("settings.sftp_speed.hint")}>
                  <select className={input} value={draft.sftp.speed_limit_kb} onChange={(e) => patch("sftp", { speed_limit_kb: Number(e.target.value) })}>
                    {SPEEDS(draft.sftp.speed_limit_kb).map((kb) => (
                      <option key={kb} value={kb}>{speedText(kb)}</option>
                    ))}
                  </select>
                </Row>
              </>
            )}
            {section === "display" && (
              <>
                <Row label={t("settings.rdp_mode")} hint={t("settings.rdp_mode.hint")}>
                  <select className={input} value={rdpMode} onChange={(e) => setRdpMode(e.target.value as RdpMode)} disabled={!defaults}>
                    <option value="embedded">{t("rdp.mode.embedded")}</option>
                    {(info?.nativeRdp || rdpMode === "external_mstsc") && <option value="external_mstsc">{t("rdp.mode.mstsc")}</option>}
                    {(info?.nativeRdp || rdpMode === "embedded_native") && <option value="embedded_native">{t("rdp.mode.native")}</option>}
                  </select>
                </Row>
                {info?.nativeRdp && (
                  <div className="mb-2 space-y-1.5 rounded-md border border-slate-800 p-3 text-xs text-slate-400" data-rdp-modes>
                    {RDP_MODE_NOTES.map(([mode, name, about]) => (
                      <p key={mode} className={mode === rdpMode ? "text-slate-200" : undefined}>
                        <span className="font-semibold">{t(name)}:</span> {t(about)}
                      </p>
                    ))}
                    <p>{t("settings.rdp_mode.about.try", { menu: t("menu.rdp_modes") })}</p>
                  </div>
                )}
                <Row label={t("settings.resolution")}>
                  <select
                    className={input}
                    value={fixed ? "fixed" : (resolution as string)}
                    disabled={!defaults}
                    onChange={(e) => {
                      const v = e.target.value;
                      setResolution(v === "fixed" ? { fixed: { width: 1920, height: 1080 } } : (v as RdpResolution));
                    }}
                  >
                    <option value="fit_to_window">{t("res.fit")}</option>
                    <option value="fullscreen">{t("res.fullscreen")}</option>
                    <option value="fixed">{t("res.fixed")}</option>
                  </select>
                  {fixed && (
                    <>
                      <input
                        type="number"
                        className={`${input} w-24`}
                        value={fixed.width}
                        onChange={(e) => setResolution({ fixed: { ...fixed, width: Number(e.target.value) } })}
                      />
                      <span>×</span>
                      <input
                        type="number"
                        className={`${input} w-24`}
                        value={fixed.height}
                        onChange={(e) => setResolution({ fixed: { ...fixed, height: Number(e.target.value) } })}
                      />
                    </>
                  )}
                </Row>
                <Row label={t("editor.rdp_clipboard")} hint={t("settings.rdp_clipboard.hint")}>
                  <Check checked={shareClipboard} disabled={!defaults} onChange={setShareClipboard} />
                </Row>
                <Row label={t("editor.vnc_clipboard")} hint={t("settings.vnc_clipboard.hint")}>
                  <Check checked={shareVnc} disabled={!defaults} onChange={setShareVnc} />
                </Row>
                <Row label={t("settings.reconnect")} hint={t("settings.reconnect.hint")}>
                  <Check checked={draft.display.auto_reconnect} onChange={(v) => patch("display", { auto_reconnect: v })} />
                </Row>
                {show("display.reconnect_attempts") && (
                  <Row label={t("settings.attempts")} hint="0–10">
                    <input
                      type="number"
                      min={0}
                      max={10}
                      className={`${input} w-24`}
                      disabled={!draft.display.auto_reconnect}
                      value={draft.display.reconnect_attempts}
                      onChange={(e) => patch("display", { reconnect_attempts: Number(e.target.value) })}
                    />
                  </Row>
                )}
              </>
            )}
            {section === "security" && (
              <>
                <Row label={t("settings.auto_lock")} hint={t("settings.auto_lock.hint")}>
                  <input
                    type="number"
                    min={0}
                    max={1440}
                    className={`${input} w-24`}
                    value={draft.security.auto_lock_minutes}
                    onChange={(e) => patch("security", { auto_lock_minutes: Number(e.target.value) })}
                  />
                  <span className="text-slate-500">{t("settings.minutes")}</span>
                </Row>
                {(["lock_closes_sessions", ...(nativeRdp ? (["lock_with_windows"] as const) : []), ...(show("security.modern_ssh_only") ? (["modern_ssh_only"] as const) : [])] as const).map((key) => (
                  <label key={key} className="flex max-w-xl items-start gap-3 py-2">
                    <span className="pt-0.5">
                      <Check checked={draft.security[key]} onChange={(v) => patch("security", { [key]: v })} />
                    </span>
                    <span>
                      <span className="block">{t(`settings.${key}`)}</span>
                      <span className="block text-xs text-slate-500">{t(`settings.${key}.hint`)}</span>
                    </span>
                  </label>
                ))}
                <h3 className="mt-5 mb-1 font-semibold">{t("settings.servers.title")}</h3>
                {(["ask_new_host_keys", "check_rdp_certificates"] as const).map((key) => (
                  <label key={key} className="flex max-w-xl items-start gap-3 py-2">
                    <span className="pt-0.5">
                      <Check checked={draft.security[key]} onChange={(v) => patch("security", { [key]: v })} />
                    </span>
                    <span>
                      <span className="block">{t(`settings.${key}`)}</span>
                      <span className="block text-xs text-slate-500">{t(`settings.${key}.hint`)}</span>
                      <span className={`mt-1 block text-xs ${draft.security[key] ? "text-slate-400" : "text-amber-400"}`}>⚠ {t(`settings.${key}.risk`)}</span>
                    </span>
                  </label>
                ))}
                {passwordless ? (
                  <>
                    <h3 className="mt-5 mb-1 font-semibold">{t("settings.pw.set_title")}</h3>
                    <p className="mb-2 max-w-md text-xs text-amber-400">{t("settings.passwordless.active")}</p>
                    <div className="flex max-w-sm flex-col gap-2">
                      <input className={input} type="password" placeholder={t("settings.pw.new")} value={pw.next} onChange={(e) => setPw({ ...pw, next: e.target.value })} />
                      <input className={input} type="password" placeholder={t("settings.pw.again")} value={pw.again} onChange={(e) => setPw({ ...pw, again: e.target.value })} />
                      <button
                        type="button"
                        className="self-start rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
                        disabled={!pw.next}
                        onClick={() => void setNewPassword()}
                      >
                        {t("settings.pw.set_button")}
                      </button>
                      {pwMsg && <p className={pwMsg.ok ? "text-emerald-400" : "text-red-400"}>{pwMsg.text}</p>}
                    </div>
                  </>
                ) : (
                <>
                <h3 className="mt-5 mb-1 font-semibold">{t("settings.pw.change_title")}</h3>
                <div className="flex max-w-sm flex-col gap-2">
                  <input className={input} type="password" placeholder={t("settings.pw.current")} value={pw.old} onChange={(e) => setPw({ ...pw, old: e.target.value })} />
                  <input className={input} type="password" placeholder={t("settings.pw.new")} value={pw.next} onChange={(e) => setPw({ ...pw, next: e.target.value })} />
                  <input className={input} type="password" placeholder={t("settings.pw.again")} value={pw.again} onChange={(e) => setPw({ ...pw, again: e.target.value })} />
                  <button
                    type="button"
                    className="self-start rounded-md bg-amber-700 px-3 py-1.5 text-white hover:bg-amber-600 disabled:opacity-50"
                    disabled={!pw.old || !pw.next}
                    onClick={() => void changePassword()}
                  >
                    {t("settings.pw.change_button")}
                  </button>
                  {pwMsg && <p className={pwMsg.ok ? "text-emerald-400" : "text-red-400"}>{pwMsg.text}</p>}
                </div>
                {hostsEncrypted !== null && <h3 className="mt-5 mb-1 font-semibold">{t("encrypt_hosts.section")}</h3>}
                {hostsEncrypted && <p className="max-w-md text-xs text-emerald-400">{t("encrypt_hosts.done")}</p>}
                {hostsEncrypted === false && (
                  <>
                    <p className="mb-2 max-w-md text-xs text-amber-400">{t("encrypt_hosts.missing")}</p>
                    <button type="button" data-encrypt-now className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600" onClick={() => void encryptHosts()}>
                      {t("encrypt_hosts.now")}
                    </button>
                    {encryptError && <p className="mt-2 text-red-400">{encryptError}</p>}
                  </>
                )}
                <h3 className="mt-5 mb-1 font-semibold">{t("settings.passwordless.section")}</h3>
                <p className="mb-2 max-w-md text-xs text-slate-500">
                  {t("settings.passwordless.info")}
                </p>
                <div className="flex max-w-sm gap-2">
                  <input className={`${input} flex-1`} type="password" placeholder={t("settings.pw.current")} value={removePw} onChange={(e) => setRemovePw(e.target.value)} />
                  <button
                    type="button"
                    className="rounded-md border border-red-800 px-3 py-1.5 text-red-300 hover:bg-red-950 disabled:opacity-50"
                    disabled={!removePw}
                    onClick={() => void removePassword()}
                  >
                    {t("settings.passwordless.button")}
                  </button>
                </div>
                </>
                )}
                {/* A new master password turns Windows Hello off: look again. */}
                <HelloSection key={pwMsg?.ok ? pwMsg.text : ""} onVault={onVault} />
                <h3 className="mt-5 mb-1 font-semibold">{t("settings.recovery.title")}</h3>
                <p className="mb-2 max-w-md text-xs text-slate-500">
                  {t("settings.recovery.info")}
                </p>
                <p className="mb-2 text-xs">
                  {t("settings.recovery.status")}{" "}
                  {hasRecovery ? <span className="text-emerald-400">{t("settings.recovery.created")}</span> : <span className="text-amber-400">{t("settings.recovery.missing")}</span>}
                </p>
                {oldRecovery && !passwordless && <p className="mb-2 max-w-md text-xs text-amber-400">{t("settings.recovery.old")}</p>}
                {passwordless ? (
                  <p className="max-w-md text-xs text-slate-400">{t("settings.recovery.needs_password")}</p>
                ) : (
                <div className="flex max-w-md gap-2">
                  <input className={`${input} flex-1`} type="password" autoComplete="off" placeholder={t("settings.pw.current")} value={recoveryPw} onChange={(e) => setRecoveryPw(e.target.value)} />
                  <button
                    type="button"
                    className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
                    disabled={!recoveryPw}
                    onClick={() => void createRecovery()}
                  >
                    {hasRecovery ? t("settings.recovery.renew") : t("settings.recovery.create")}
                  </button>
                </div>
                )}
                {recoveryError && <p className="mt-2 text-red-400">{recoveryError}</p>}
                {recoveryCode && (
                  <div className="mt-3 max-w-md rounded-md border border-amber-700 bg-amber-950/30 p-3">
                    <p className="mb-2 text-xs text-amber-300">{t("settings.recovery.save_now")}</p>
                    <div className="flex items-center gap-2">
                      <code className="select-all rounded bg-slate-950 px-2 py-1 font-mono text-base tracking-wider">{recoveryCode}</code>
                      <CopyButton text={recoveryCode} secret />
                    </div>
                  </div>
                )}
              </>
            )}
            {section === "backup" && (
              <BackupSection advanced={advanced} teamAdmin={teamAdmin} store={info?.store ?? false} value={draft.backup} status={backup} onChange={(v) => patch("backup", v)} onStatus={(s) => { setBackup(s); setError(null); }} onConfig={onConfig} unsaved={JSON.stringify(draft) !== JSON.stringify(settings)} />
            )}
            {section === "about" && <AboutPanel info={info} onUpdate={onUpdate} />}
            {section === "help" && <HelpPanel info={info} />}
            {more && (
              <p className="mt-4 flex items-center gap-3 border-t border-slate-800 pt-3 text-xs text-slate-500" data-more-settings>
                {t("mode.more_settings")}
                <button type="button" className="shrink-0 rounded-md border border-slate-700 px-2 py-1 text-slate-300 hover:bg-slate-800" onClick={() => patch("general", { advanced: true })}>
                  {t("mode.show")}
                </button>
              </p>
            )}
          </div>
        </div>
        <div className="flex items-center gap-2 border-t border-slate-800 p-3">
          {error && <span className="mr-auto text-red-400">{error}</span>}
          {!error && (
            <span className="mr-auto text-emerald-400" role="status">
              {savedForm === form && t("settings.saved")}
            </span>
          )}
          <button className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t(changed ? "common.cancel" : "common.close")}
          </button>
          <button className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50" disabled={saving} onClick={() => void save()}>
            {saving ? t("common.saving") : t("common.save")}
          </button>
        </div>
      </Movable>
      {carriers && (
        <DefaultLoginUpdate tree={tree} carriers={carriers} busy={saving} onSave={(ids) => void save(ids)} onCancel={() => setCarriers(null)} />
      )}
    </div>
  );
}
