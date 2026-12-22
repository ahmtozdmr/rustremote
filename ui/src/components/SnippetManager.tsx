import { useState } from "react";
import { api, confirmDelete, errorText, type Snippet } from "../api";
import { t } from "../i18n";

interface Props {
  snippets: Snippet[];
  canRun: boolean;
  onChange: (list: Snippet[]) => void;
  onRun: (snippet: Snippet) => void;
}

const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none focus:border-sky-500";
const action = "shrink-0 rounded px-1 text-xs text-slate-400 hover:bg-slate-700 hover:text-slate-200 disabled:pointer-events-none disabled:opacity-30";

function blank(): Snippet {
  return { id: crypto.randomUUID(), name: "", command: "", description: null, tags: [], protocols: [] };
}

/** Snippet list with inline editing, for the sidebar's Tools view. */
export default function SnippetManager({ snippets, canRun, onChange, onRun }: Props) {
  const [editing, setEditing] = useState<Snippet | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function save() {
    if (!editing) return;
    try {
      onChange(await api.snippetSave(editing));
      setEditing(null);
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function remove(snippet: Snippet) {
    if (!(await confirmDelete(t("snippet.delete_confirm", { name: snippet.name })))) return;
    try {
      onChange(await api.snippetDelete(snippet.id));
    } catch (err) {
      setError(errorText(err));
    }
  }

  const form = editing && (
    <form
      className="space-y-2 rounded-md border border-slate-700 p-2"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <input
        className={input}
        placeholder={t("snippet.name")}
        aria-label={t("snippet.name")}
        value={editing.name}
        onChange={(e) => setEditing({ ...editing, name: e.target.value })}
        autoFocus
      />
      <textarea
        className={`${input} h-20 font-mono`}
        placeholder={t("snippet.command")}
        aria-label={t("snippet.command")}
        value={editing.command}
        onChange={(e) => setEditing({ ...editing, command: e.target.value })}
      />
      <input
        className={input}
        placeholder={t("snippet.tags")}
        aria-label={t("snippet.tags")}
        defaultValue={editing.tags.join(", ")}
        onChange={(e) => setEditing({ ...editing, tags: e.target.value.split(",").map((tag) => tag.trim()).filter(Boolean) })}
      />
      <div className="flex justify-end gap-2 text-xs">
        <button type="button" className="rounded-md px-2 py-1 hover:bg-slate-800" onClick={() => setEditing(null)}>
          {t("common.cancel")}
        </button>
        <button type="submit" className="rounded-md bg-sky-600 px-2 py-1 text-white hover:bg-sky-500 disabled:opacity-50" disabled={!editing.name.trim() || !editing.command}>
          {t("common.save")}
        </button>
      </div>
    </form>
  );

  return (
    <div className="space-y-1">
      {snippets.length === 0 && !editing && <p className="text-xs text-slate-500">{t("snippet.empty")}</p>}
      {snippets.map((sn) =>
        editing?.id === sn.id ? (
          <div key={sn.id}>{form}</div>
        ) : (
          <div key={sn.id} className="flex items-center gap-0.5 rounded-md px-1.5 py-1 hover:bg-slate-800">
            <div className="min-w-0 flex-1" title={sn.command}>
              <div className="truncate text-xs">{sn.name}</div>
              <code className="block truncate text-[11px] text-slate-500">{sn.command}</code>
            </div>
            <button
              type="button"
              className={`${action} text-emerald-400`}
              disabled={!canRun}
              title={t("snippet.run")}
              aria-label={t("snippet.run")}
              onClick={() => onRun(sn)}
            >
              ▶
            </button>
            <button type="button" className={action} title={t("snippet.edit")} aria-label={t("snippet.edit")} onClick={() => setEditing({ ...sn })}>
              ✎
            </button>
            <button type="button" className={action} title={t("common.delete")} aria-label={t("common.delete")} onClick={() => void remove(sn)}>
              ×
            </button>
          </div>
        ),
      )}
      {editing && !snippets.some((sn) => sn.id === editing.id) && form}
      {!editing && (
        <button type="button" className="w-full rounded-md border border-dashed border-slate-700 py-1 text-xs text-slate-400 hover:bg-slate-800" onClick={() => setEditing(blank())}>
          + {t("snippet.new")}
        </button>
      )}
      {!canRun && snippets.length > 0 && <p className="pt-1 text-[11px] text-slate-500">{t("app.snippet_needs_terminal")}</p>}
      {error && <p className="text-xs text-red-400">{error}</p>}
    </div>
  );
}
