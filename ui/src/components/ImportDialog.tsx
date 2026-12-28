import { useMemo, useState } from "react";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import { api, errorText, type BackupNotes, type ImportPreview, type ImportReport, type ImportWarning, type Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { exportName } from "../fileName";
import { t } from "../i18n";
import type { PortChoices } from "../importPorts";
import { folderChoices, hostsOf } from "../selection";
import { PortChoice, PortResult } from "./ImportPorts";
import Movable from "./Movable";

interface Props {
  tree: Tree;
  /** Folder to export: opens on the export tab. */
  folder?: string | null;
  /** Opens on the export tab. */
  toExport?: boolean;
  onClose: () => void;
  onImported: (tree: Tree, report: ImportReport) => void;
}

type Source = "mremoteng" | "csv" | "restore" | "export";

const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";
const secondary = "rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800 disabled:opacity-50";

function Warnings({ items }: { items: ImportWarning[] }) {
  if (items.length === 0) return null;
  return (
    <>
      <p className="text-amber-400">{t("import.warnings", { n: items.length })}</p>
      <ul className="max-h-60 list-disc overflow-y-auto pl-5 text-xs text-slate-400">
        {items.map((w, i) => (
          <li key={i}>{t(`import.warn.${w.code}`, { line: w.line, name: w.name, value: w.value, n: w.n })}</li>
        ))}
      </ul>
    </>
  );
}

export default function ImportDialog({ tree, folder: chosen = null, toExport = false, onClose, onImported }: Props) {
  const [source, setSource] = useState<Source>(chosen || toExport ? "export" : "mremoteng");
  const [path, setPath] = useState("");
  const [password, setPassword] = useState("");
  const [password2, setPassword2] = useState("");
  const [folder, setFolder] = useState("mRemoteNG");
  // What the export contains; null = everything.
  const [exported, setExported] = useState<string | null>(chosen);
  const folders = useMemo(() => folderChoices(tree, new Set()), [tree]);
  const exportedName = tree.nodes.find((n) => n.id === exported)?.name ?? null;
  const exportedHosts = exported ? hostsOf(tree, [exported]).length : tree.nodes.filter((n) => !n.isFolder).length;
  const nothing = exported !== null && exportedHosts === 0;
  const [includePasswords, setIncludePasswords] = useState(false);
  // On a new computer the settings of the old one are wanted; elsewhere they would replace what was chosen here.
  const [withSettings, setWithSettings] = useState(() => tree.nodes.every((n) => n.isFolder));
  const [busy, setBusy] = useState(false);
  // A running import or export is not interrupted.
  useLayer(ESC.dialog, () => void (busy || onClose()));
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  // Protocols for hosts that come with a port only.
  const [choices, setChoices] = useState<PortChoices>({});
  /** Restore: what the file would do beyond adding hosts, shown before anything is written. */
  const [notes, setNotes] = useState<BackupNotes | null>(null);
  const [addTools, setAddTools] = useState(false);
  const [lowerSecurity, setLowerSecurity] = useState(false);
  const [report, setReport] = useState<ImportReport | null>(null);

  function dropPreview() {
    setPreview(null);
    setNotes(null);
    setAddTools(false);
    setLowerSecurity(false);
    setChoices({});
  }

  function switchSource(next: Source) {
    setSource(next);
    setPath("");
    setPassword("");
    setPassword2("");
    dropPreview();
    setError(null);
    setNotice(null);
  }

  async function loadPreview(p: string) {
    dropPreview();
    setError(null);
    if (!p.trim()) return;
    try {
      setPreview(await api.importCsvPreview(p));
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function pick() {
    const filters =
      source === "csv"
        ? [{ name: "CSV", extensions: ["csv", "txt"] }]
        : source === "restore"
          ? [{ name: t("import.backup_file"), extensions: ["rustbackup"] }]
          : [{ name: "mRemoteNG", extensions: ["xml"] }];
    const picked = await open({ multiple: false, directory: false, filters });
    if (typeof picked === "string") {
      setPath(picked);
      dropPreview();
      if (source === "csv") void loadPreview(picked);
    }
  }

  async function busyRun(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await action();
    } catch (err) {
      const code = (err as { code?: string }).code;
      setError(
        code === "import_wrong_password"
          ? t("import.wrong_password")
          : code === "wrong_password"
            ? t("import.wrong_backup_password")
            : errorText(err),
      );
    } finally {
      setBusy(false);
    }
  }

  async function saveTemplate() {
    const target = await save({ defaultPath: t("import.template_name"), filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (!target) return;
    await busyRun(async () => {
      await api.csvTemplateSave(target);
      setNotice(t("import.template_saved", { path: target }));
    });
  }

  async function exportCsv() {
    if (includePasswords) {
      const ok = await ask(t("export.plain_confirm"), {
        title: t("export.include_passwords"),
        kind: "warning",
        okLabel: t("export.continue"),
        cancelLabel: t("common.cancel"),
      });
      if (!ok) return;
    }
    const target = await save({ defaultPath: exportName(t("export.csv_name"), exportedName), filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (!target) return;
    await busyRun(async () => {
      const n = await api.exportCsvFile(target, includePasswords, exported);
      setNotice(t("export.csv_done", { n, path: target }));
    });
  }

  async function exportBackup() {
    if (password.length < 8) return setError(t("export.password_short"));
    if (password !== password2) return setError(t("export.password_mismatch"));
    const target = await save({ defaultPath: exportName("rustremote.rustbackup", exportedName), filters: [{ name: t("import.backup_file"), extensions: ["rustbackup"] }] });
    if (!target) return;
    await busyRun(async () => {
      const n = await api.backupExport(target, password, exported);
      setPassword("");
      setPassword2("");
      setNotice(t("export.backup_done", { n, path: target }));
    });
  }

  function run() {
    void busyRun(async () => {
      // Hosts with a port only are shown before anything is written.
      if (source === "mremoteng" && !preview) {
        const found = await api.importMremotengPreview(path, password || null);
        if (found.byPort.length > 0) return setPreview(found);
      }
      if (source === "restore" && !notes) {
        const found = await api.backupLook(path, password, withSettings);
        if (found.tools.length > 0 || found.lessSafe.length > 0) return setNotes(found);
      }
      const out =
        source === "csv"
          ? await api.importCsvFile(path, choices)
          : source === "restore"
            ? await api.backupImport(path, password, withSettings, lowerSecurity, addTools, t("import.backup_word"))
            : await api.importMremoteng(path, password || null, folder, choices);
      onImported(out.tree, out.report);
      setPassword("");
      setReport(out.report);
    });
  }

  const tabBtn = (s: Source, label: string) => (
    <button
      type="button"
      onClick={() => switchSource(s)}
      className={`rounded-md px-3 py-1 ${source === s ? "bg-sky-800 text-white" : "text-slate-400 hover:bg-slate-800"}`}
    >
      {label}
    </button>
  );

  const fileLabel = t(source === "csv" ? "import.csv_file" : source === "restore" ? "import.restore_file" : "import.xml_file");
  const placeholder =
    source === "csv" ? "C:\\rustremote.csv" : source === "restore" ? "C:\\rustremote.rustbackup" : "%APPDATA%\\mRemoteNG\\confCons.xml";

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable className="flex max-h-[85vh] w-[40rem] flex-col rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="mb-3 text-base font-semibold">{t("menu.import_export")}</h2>
        {report ? (
          <div className="flex min-h-0 flex-col gap-2">
            <p className="text-emerald-400">
              {t(report.folder ? "import.result_into" : "import.result", {
                folder: report.folder ?? "",
                connections: report.connections,
                folders: report.folders,
                credentials: report.credentials,
              })}
            </p>
            {report.settings !== "not_asked" && (
              <p className={report.settings === "restored" ? "text-emerald-400" : "text-amber-400"}>{t(`import.settings_${report.settings}`)}</p>
            )}
            <PortResult groups={report.byPort} />
            <Warnings items={report.warnings} />
            <div className="mt-2 flex justify-end">
              <button className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600" onClick={onClose}>
                {t("common.ok")}
              </button>
            </div>
          </div>
        ) : (
          <form
            className="flex min-h-0 flex-col gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              if (source !== "export") run();
            }}
          >
            <div className="flex flex-wrap gap-1">
              {tabBtn("mremoteng", "mRemoteNG")}
              {tabBtn("csv", t("import.tab_csv"))}
              {tabBtn("restore", t("import.tab_restore"))}
              {tabBtn("export", t("import.tab_export"))}
            </div>

            {source !== "export" && (
              <label className="flex flex-col gap-1">
                <span className="text-slate-400">{fileLabel}</span>
                <div className="flex gap-2">
                  <input
                    className={input}
                    value={path}
                    onChange={(e) => {
                      setPath(e.target.value);
                      dropPreview();
                    }}
                    onBlur={() => source === "csv" && !preview && void loadPreview(path)}
                    placeholder={placeholder}
                  />
                  <button type="button" className={secondary} onClick={() => void pick()}>
                    {t("common.browse")}
                  </button>
                </div>
              </label>
            )}

            {source === "mremoteng" && (
              <>
                <label className="flex flex-col gap-1">
                  <span className="text-slate-400">{t("import.mremote_password")}</span>
                  <input className={input} type="password" value={password} onChange={(e) => { setPassword(e.target.value); dropPreview(); }} autoComplete="off" />
                </label>
                <label className="flex flex-col gap-1">
                  <span className="text-slate-400">{t("import.target_folder")}</span>
                  <input className={input} value={folder} onChange={(e) => setFolder(e.target.value)} />
                </label>
              </>
            )}

            {source === "csv" && (
              <div className="flex flex-col gap-2 text-xs">
                <p className="text-slate-500">
                  {t("import.csv_help")}
                </p>
                <div>
                  <button type="button" className={secondary} onClick={() => void saveTemplate()}>
                    {t("import.template_button")}
                  </button>
                </div>
              </div>
            )}

            {preview && (
              <div className="flex min-h-0 flex-col gap-2 overflow-y-auto text-xs">
                <div className="flex flex-col gap-1 rounded-md border border-slate-800 p-2">
                  <p className="text-slate-300">
                    {t("import.preview", { folders: preview.folders, connections: preview.connections, credentials: preview.credentials })}
                  </p>
                  <Warnings items={preview.warnings} />
                </div>
                <PortChoice groups={preview.byPort} choices={choices} onChange={setChoices} />
              </div>
            )}

            {source === "restore" && (
              <>
                <label className="flex flex-col gap-1">
                  <span className="text-slate-400">{t("import.backup_password")}</span>
                  <input className={input} type="password" value={password} onChange={(e) => { setPassword(e.target.value); dropPreview(); }} autoComplete="off" />
                </label>
                <label className="flex items-start gap-2">
                  <input type="checkbox" className="mt-1" checked={withSettings} onChange={(e) => { setWithSettings(e.target.checked); dropPreview(); }} />
                  <span>
                    {t("import.restore_settings")}
                    <span className="block text-xs text-slate-500">{t("import.restore_settings_hint")}</span>
                  </span>
                </label>
                <p className="text-xs text-slate-500">
                  {t("import.restore_help")}
                </p>
                {notes && (
                  <div role="alert" data-restore-notes className="flex min-h-0 flex-col gap-2 overflow-y-auto rounded-md border border-amber-700 bg-amber-950/30 p-3">
                    {notes.tools.length > 0 && (
                      <>
                        <p className="text-amber-300">{t("import.tools_found")}</p>
                        <ul className="space-y-1 text-xs">
                          {notes.tools.map((tool) => (
                            <li key={tool.id}>
                              {tool.name}
                              <code className="block select-text break-all text-slate-400">{`${tool.program} ${tool.args}`}</code>
                            </li>
                          ))}
                        </ul>
                        <label className="flex items-center gap-2">
                          <input type="checkbox" checked={addTools} onChange={(e) => setAddTools(e.target.checked)} />
                          {t("import.tools_add")}
                        </label>
                      </>
                    )}
                    {notes.lessSafe.length > 0 && (
                      <>
                        <p className="text-amber-300">{t("import.less_safe")}</p>
                        <ul className="list-disc pl-5 text-xs">
                          {notes.lessSafe.map((key) => (
                            <li key={key}>{t(key === "auto_lock_minutes" ? "settings.auto_lock" : `settings.${key}`)}</li>
                          ))}
                        </ul>
                        <label className="flex items-center gap-2">
                          <input type="checkbox" checked={lowerSecurity} onChange={(e) => setLowerSecurity(e.target.checked)} />
                          {t("import.less_safe_take")}
                        </label>
                      </>
                    )}
                  </div>
                )}
              </>
            )}

            {source === "export" && (
              <div className="flex min-h-0 flex-col gap-4 overflow-y-auto pr-3">
                <label className="flex flex-col gap-1">
                  <span className="text-slate-400">{t("export.scope")}</span>
                  <select
                    className={input}
                    value={exported ?? ""}
                    disabled={busy}
                    onChange={(e) => {
                      setExported(e.target.value || null);
                      setNotice(null);
                    }}
                  >
                    <option value="">{t("export.scope_all")}</option>
                    {folders.map((f) => (
                      <option key={f.id} value={f.id}>
                        {f.label}
                      </option>
                    ))}
                  </select>
                  <span className="text-xs text-slate-500">
                    {t(exported ? "export.scope_folder_hint" : "export.scope_all_hint", { n: exportedHosts })}
                  </span>
                </label>
                <section className="flex flex-col gap-2 rounded-md border border-slate-800 p-3">
                  <h3 className="font-semibold">{t("export.csv_title")}</h3>
                  <p className="text-xs text-slate-500">
                    {t("export.csv_help")}
                  </p>
                  <label className="flex items-center gap-2">
                    <input type="checkbox" checked={includePasswords} onChange={(e) => setIncludePasswords(e.target.checked)} />
                    {t("export.include_passwords")}
                  </label>
                  {includePasswords && (
                    <p className="rounded border border-red-800 bg-red-950/40 p-2 text-xs text-red-300">
                      {t("export.plain_warning")}
                    </p>
                  )}
                  <div>
                    <button type="button" className={secondary} disabled={busy || nothing} onClick={() => void exportCsv()}>
                      {t("export.csv_button")}
                    </button>
                  </div>
                </section>
                <section className="flex flex-col gap-2 rounded-md border border-slate-800 p-3">
                  <h3 className="font-semibold">{t("export.backup_title")}</h3>
                  <p className="text-xs text-slate-500">
                    {t("export.backup_help")}
                    {exported && ` ${t("export.backup_folder_help")}`}
                  </p>
                  <input className={input} type="password" placeholder={t("export.password_new")} value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" />
                  <input className={input} type="password" placeholder={t("export.password_again")} value={password2} onChange={(e) => setPassword2(e.target.value)} autoComplete="new-password" />
                  <div>
                    <button type="button" className={secondary} disabled={busy || nothing || !password} onClick={() => void exportBackup()}>
                      {t("export.backup_button")}
                    </button>
                  </div>
                </section>
              </div>
            )}

            {notice && <p className="text-xs text-emerald-400">{notice}</p>}
            {error && <p className="text-red-400">{error}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
                {t(source === "export" ? "common.close" : "common.cancel")}
              </button>
              {source !== "export" && (
                <button
                  className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
                  disabled={
                    busy || !path.trim() || (source === "csv" && (!preview || preview.connections === 0)) || (source === "restore" && !password)
                  }
                >
                  {t(busy ? "import.busy" : source === "restore" ? "import.restore" : "import.import")}
                </button>
              )}
            </div>
          </form>
        )}
      </Movable>
    </div>
  );
}
