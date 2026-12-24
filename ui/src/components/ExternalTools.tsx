import { useRef, useState, type FormEvent } from "react";
import { open as openFile } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type ExternalTool } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { insertAt, TOOL_SAMPLES, TOOL_VARIABLES } from "../externalTools";
import { t, useLang } from "../i18n";
import Movable from "./Movable";
import { Check, input } from "./settingsForm";

const EMPTY = { name: "", program: "", args: "", console: false };
const quiet = "rounded-md px-3 py-1.5 hover:bg-slate-800";
const primary = "rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50";

/** The user's own programs for the menu of a host: list and form. */
export default function ExternalTools({ tools, onTools, onClose }: { tools: ExternalTool[]; onTools: (tools: ExternalTool[]) => void; onClose: () => void }) {
  useLang();
  /** Tool in the form; null = the list. */
  const [draft, setDraft] = useState<ExternalTool | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const args = useRef<HTMLInputElement>(null);

  function show(tool: ExternalTool | null) {
    setError(null);
    setDraft(tool);
  }
  // Esc leaves the form first, then the window.
  useLayer(ESC.dialog, () => (draft ? show(null) : onClose()));

  const change = (patch: Partial<ExternalTool>) => {
    setError(null);
    setDraft((now) => now && { ...now, ...patch });
  };

  async function changeList(action: () => Promise<ExternalTool[]>) {
    setBusy(true);
    try {
      onTools(await action());
      show(null);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  async function remove(tool: ExternalTool) {
    if (await confirmDelete(t("tools.delete_confirm", { name: tool.name }))) await changeList(() => api.toolDelete(tool.id));
  }

  async function browse() {
    const path = await openFile({ multiple: false, title: t("tools.program") });
    if (typeof path === "string") change({ program: path });
  }

  function insert(name: string) {
    if (!draft) return;
    const field = args.current;
    const at = insertAt(draft.args, field?.selectionStart ?? draft.args.length, field?.selectionEnd ?? draft.args.length, `{{${name}}}`);
    change({ args: at.value });
    requestAnimationFrame(() => {
      field?.focus();
      field?.setSelectionRange(at.cursor, at.cursor);
    });
  }

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("tools.title")} className="flex max-h-[88vh] w-[38rem] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-6 text-sm">
        {draft ? (
          <form
            className="flex min-h-0 flex-col gap-3 overflow-y-auto"
            onSubmit={(e: FormEvent) => {
              e.preventDefault();
              if (!busy) void changeList(() => api.toolSave(draft));
            }}
          >
            <h2 className="text-base font-semibold">{t(tools.some((tool) => tool.id === draft.id) ? "tools.edit_title" : "tools.new")}</h2>
            <label className="block space-y-1">
              <span className="text-slate-400">{t("editor.name")}</span>
              <input className={input} autoFocus value={draft.name} maxLength={80} onChange={(e) => change({ name: e.target.value })} />
            </label>
            <div className="space-y-1">
              <label htmlFor="tool-program" className="text-slate-400">{t("tools.program")}</label>
              <div className="flex gap-2">
                <input id="tool-program" className={`${input} font-mono`} spellCheck={false} value={draft.program} maxLength={2000} onChange={(e) => change({ program: e.target.value })} />
                <button type="button" className="shrink-0 rounded-md border border-slate-700 px-3 hover:bg-slate-800" onClick={() => void browse()}>
                  {t("tools.browse")}
                </button>
              </div>
              <p className="text-xs text-slate-500">{t("tools.program_hint")}</p>
            </div>
            <div className="space-y-1.5">
              <label htmlFor="tool-args" className="text-slate-400">{t("tools.args")}</label>
              <input id="tool-args" ref={args} className={`${input} font-mono`} spellCheck={false} value={draft.args} maxLength={2000} placeholder="{{host}}" onChange={(e) => change({ args: e.target.value })} />
              <div className="flex flex-wrap gap-1.5">
                {TOOL_VARIABLES.map((name) => (
                  <button key={name} type="button" title={t(`tools.var.${name}`)} className="rounded-full border border-slate-700 px-2 py-0.5 font-mono text-xs text-slate-300 hover:border-slate-500" onClick={() => insert(name)}>
                    {`{{${name}}}`}
                  </button>
                ))}
              </div>
              <p className="text-xs text-slate-500">{t("tools.args_hint")}</p>
            </div>
            <label className="flex items-start gap-2">
              <Check checked={draft.console} onChange={(console) => change({ console })} />
              <span>
                {t("tools.console")}
                <span className="block text-xs text-slate-500">{t("tools.console_hint")}</span>
              </span>
            </label>
            {error && <p role="alert" className="whitespace-pre-line text-red-400">{error}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" className={quiet} onClick={() => show(null)}>
                {t("common.cancel_btn")}
              </button>
              <button type="submit" disabled={busy || !draft.name.trim() || !draft.program.trim()} className={primary}>
                {t("common.save")}
              </button>
            </div>
          </form>
        ) : (
          <>
            <h2 className="text-base font-semibold">{t("tools.title")}</h2>
            <p className="text-xs text-slate-500">{t("tools.intro")}</p>
            {tools.length > 0 && (
              <ul className="min-h-0 divide-y divide-slate-800 overflow-y-auto rounded-lg border border-slate-800">
                {tools.map((tool) => (
                  <li key={tool.id} className="flex items-center gap-2 px-3 py-2">
                    <span className="min-w-0 flex-1">
                      <span className="block truncate">{tool.name}</span>
                      <span className="block truncate font-mono text-xs text-slate-500" title={`${tool.program} ${tool.args}`}>{`${tool.program} ${tool.args}`}</span>
                    </span>
                    <button type="button" className="rounded px-2 py-1 text-xs hover:bg-slate-800" onClick={() => show(tool)}>
                      {t("menu.edit")}
                    </button>
                    <button type="button" className="rounded px-2 py-1 text-xs text-red-400 hover:bg-slate-800" onClick={() => void remove(tool)}>
                      {t("menu.delete")}
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-xs text-slate-500">{t("tools.samples")}</span>
              {TOOL_SAMPLES.map((sample) => (
                <button key={sample.name} type="button" className="rounded-full border border-slate-700 px-2 py-0.5 text-xs text-slate-300 hover:border-slate-500" onClick={() => show({ ...sample, id: crypto.randomUUID() })}>
                  {sample.name}
                </button>
              ))}
            </div>
            {error && <p role="alert" className="whitespace-pre-line text-red-400">{error}</p>}
            <div className="flex justify-end gap-2">
              <button type="button" className={quiet} onClick={onClose}>
                {t("common.close")}
              </button>
              <button type="button" className={primary} onClick={() => show({ ...EMPTY, id: crypto.randomUUID() })}>
                {t("tools.new")}
              </button>
            </div>
          </>
        )}
      </Movable>
    </div>
  );
}
