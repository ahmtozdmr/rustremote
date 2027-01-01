import { useState } from "react";
import { api, errorText, type AppInfo } from "../api";
import { t } from "../i18n";
import { isMac } from "../mac";
import { runMode } from "../runMode";

/** Keys that are words, not symbols, are dictionary entries. */
const SHORTCUTS: [string, string][] = [
  ["Ctrl+K", "shortcut.palette"],
  ["Ctrl+Shift+Q", "shortcut.quick"],
  ["Ctrl+Shift+K", "shortcut.commands"],
  ["Ctrl+,", "shortcut.settings"],
  ["Ctrl+S", "shortcut.save"],
  ["Ctrl+D", "shortcut.clone"],
  ["F2", "shortcut.edit"],
  ["shortcut.key.ctrl_shift_click", "shortcut.select_rows"],
  ["Ctrl+Shift+W", "shortcut.close_tab"],
  ["Ctrl+Shift+F", "shortcut.terminal_search"],
  ["Ctrl+Shift+S", "shortcut.sftp"],
  ["Ctrl+Shift+E", "shortcut.other_pane"],
  ["Ctrl+C", isMac ? "shortcut.terminal_copy_mac" : "shortcut.terminal_copy"],
  ["Ctrl+V", isMac ? "shortcut.terminal_paste_mac" : "shortcut.terminal_paste"],
  ["shortcut.key.shift_drag", "shortcut.terminal_select"],
  ["shortcut.key.ctrl_click", "shortcut.terminal_link"],
  ["shortcut.key.ctrl_wheel", "shortcut.font_size"],
  ["shortcut.key.drag_tab", "shortcut.tab_order"],
  ["Esc", "shortcut.escape"],
  ["shortcut.key.double_click", "shortcut.open"],
  ["shortcut.key.right_click", "shortcut.right_click"],
];

const TIPS = ["search", "mode", "bulk", "run", "kinds", "config", "net", "where", "firewall", "tags", "colors", "single_tab", "split", "window", "workspaces", "ssh_agent", "sftp", "file_editor", "port_test", "generator", "ip_calc", "paste", "rollback", "monitor", "trace", "template", "tftp", "docker", "tunnel", "jump", "smb", "tools", "devices", "management", "virtual", "ip_scan", "duplicates", "deleted", "team", "commands", "logs", "serial", "rdp_errors", "old_windows", "web_cert", "backup"];

function Card({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-md border border-slate-800 p-3">
      <h4 className="mb-2 text-xs font-semibold uppercase tracking-wide text-slate-300">{title}</h4>
      {children}
    </section>
  );
}

/** Settings > Help: shortcuts, short how-tos and diagnostics. */
export default function HelpPanel({ info }: { info: AppInfo | null }) {
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);

  async function run(action: () => Promise<string | null>) {
    setNote(null);
    try {
      const text = await action();
      if (text) setNote({ ok: true, text });
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  const openFolder = () =>
    run(async () => {
      await api.logOpenFolder();
      return null;
    });

  const copyErrors = () =>
    run(async () => {
      const log = await api.logTail();
      if (!log.trim()) return t("help.log_empty");
      await navigator.clipboard.writeText(log);
      return t("common.copied");
    });

  const button = "rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800";
  return (
    <div className="space-y-4">
      <Card title={t("help.shortcuts")}>
        <dl className="grid grid-cols-[auto_1fr] items-baseline gap-x-4 gap-y-1.5">
          {SHORTCUTS.map(([key, what]) => (
            <div key={key} className="contents">
              <dt>
                <kbd className="whitespace-nowrap rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5 text-xs">{t(key)}</kbd>
              </dt>
              <dd className="text-slate-300">{t(what)}</dd>
            </div>
          ))}
        </dl>
      </Card>

      <div className="grid gap-3 sm:grid-cols-2">
        {TIPS.map((tip) => (
          <Card key={tip} title={t(`help.${tip}.title`)}>
            <p className="text-xs leading-relaxed text-slate-300">{t(`help.${tip}.text`)}</p>
          </Card>
        ))}
      </div>

      <Card title={t("help.diagnostics")}>
        <p className="text-slate-300">
          RustRemote {info ? t("about.version", { version: info.version }) : "…"}
          {info && <span className="text-slate-500"> · {runMode(info)}</span>}
        </p>
        <p className="mb-3 mt-1 text-xs text-slate-500">{t("help.log_hint")}</p>
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" className={button} onClick={() => void openFolder()}>
            {t("help.open_logs")}
          </button>
          <button type="button" className={button} onClick={() => void copyErrors()}>
            {t("help.copy_errors")}
          </button>
          {note && (
            <span role="status" className={`select-text text-xs ${note.ok ? "text-slate-400" : "text-red-400"}`}>
              {note.text}
            </span>
          )}
        </div>
      </Card>
    </div>
  );
}
