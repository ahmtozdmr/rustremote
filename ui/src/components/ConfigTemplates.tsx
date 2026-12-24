import { useEffect, useMemo, useState } from "react";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type ConfigTemplate } from "../api";
import { commandParams } from "../commands";
import { EMPTY_TABLE, fileNameOf, generate, nameColumn, parsePasted, SAMPLE, toTable, type Config, type Problem, type Table } from "../configTemplate";
import { t, useLang } from "../i18n";
import { Frame, plain, primary, quiet } from "./BulkCommand";
import { input } from "./settingsForm";

interface Draft {
  /** Null = not stored yet. */
  id: string | null;
  name: string;
  text: string;
}

const NEW: Draft = { id: null, name: "", text: "" };

/**
 * Kept while the window is closed: the texts are pasted into one console after
 * the other. The table may hold passwords and goes when the vault is locked.
 */
let kept: { draft: Draft; table: Table; copied: ReadonlySet<number> } = { draft: NEW, table: EMPTY_TABLE, copied: new Set() };
export function forgetTemplateTable() {
  kept = { ...kept, table: EMPTY_TABLE, copied: new Set() };
}

function problemText(problem: Problem): string {
  return t(`template.problem_${problem.kind}`, { names: problem.names.join(", ") });
}

/** One configuration per row of a table, from one template. Sends nothing. */
export default function ConfigTemplates({ onClose }: { onClose: () => void }) {
  useLang();
  const [list, setList] = useState<ConfigTemplate[]>([]);
  const [draft, setDraft] = useState(kept.draft);
  const [table, setTable] = useState(kept.table);
  const [copied, setCopied] = useState(kept.copied);
  const [step, setStep] = useState<"edit" | "result">("edit");
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    kept = { draft, table, copied };
  }, [draft, table, copied]);
  useEffect(() => {
    api.templateList().then(setList).catch((err) => setError(errorText(err)));
  }, []);

  const stored = list.find((template) => template.id === draft.id);
  const dirty = stored ? stored.name !== draft.name || stored.text !== draft.text : draft.text.trim() !== "" || draft.name.trim() !== "";
  const params = useMemo(() => commandParams(draft.text), [draft.text]);
  const result = useMemo(() => generate(draft.text, table), [draft.text, table]);
  const ready = result.configs.filter((config) => config.text !== null).length;
  const changeDraft = (patch: Partial<Draft>) => {
    setDraft((now) => ({ ...now, ...patch }));
    if (patch.text !== undefined) setCopied(new Set());
    setNote(null);
    setError(null);
  };
  const changeTable = (next: Table) => {
    setTable(next);
    setCopied(new Set());
  };

  async function show(next: Draft) {
    if (dirty && !(await ask(t("template.discard_confirm"), { title: "RustRemote", kind: "warning", okLabel: t("template.discard"), cancelLabel: t("common.cancel") }))) return;
    setDraft(next);
    setCopied(new Set());
    setError(null);
    setNote(null);
  }
  async function save() {
    try {
      const id = draft.id ?? crypto.randomUUID();
      const next = await api.templateSave({ id, name: draft.name, text: draft.text });
      const saved = next.find((template) => template.id === id);
      setList(next);
      if (saved) setDraft(saved);
      setNote(t("template.saved"));
      setError(null);
    } catch (err) {
      setError(errorText(err));
    }
  }
  async function remove() {
    if (!stored || !(await confirmDelete(t("template.delete_confirm", { name: stored.name })))) return;
    try {
      setList(await api.templateDelete(stored.id));
      setDraft(NEW);
    } catch (err) {
      setError(errorText(err));
    }
  }

  if (step === "result")
    return (
      <Results
        template={draft.name || t("template.untitled")}
        configs={result.configs}
        copied={copied}
        onCopied={(row) => setCopied((now) => new Set([...now, row]))}
        onBack={() => setStep("edit")}
        onClose={onClose}
      />
    );

  return (
    <Frame
      title={t("template.title")}
      onClose={onClose}
      side={<span className="text-xs text-slate-500">{t("template.sends_nothing")}</span>}
      footer={
        <>
          <p className={`mr-auto min-w-0 flex-1 text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`} role={error ? "alert" : undefined}>{error ?? note ?? ""}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" data-template-go className={primary} disabled={ready === 0} onClick={() => setStep("result")}>
            {t("template.show", { n: ready })}
          </button>
        </>
      }
    >
      <div className="grid min-h-0 flex-1 grid-cols-2 gap-4">
        <section className="flex min-h-0 flex-col gap-2">
          <div className="flex items-center gap-2">
            <select
              className={input}
              aria-label={t("template.stored")}
              value={draft.id ?? ""}
              onChange={(e) => void show(list.find((template) => template.id === e.target.value) ?? NEW)}
            >
              <option value="">{t("template.new")}</option>
              {list.map((template) => <option key={template.id} value={template.id}>{template.name}</option>)}
            </select>
            {stored && <button type="button" className={`${plain} text-red-400`} onClick={() => void remove()}>{t("menu.delete")}</button>}
          </div>
          <div className="flex items-center gap-2">
            <input className={input} aria-label={t("template.name")} placeholder={t("template.name")} maxLength={80} value={draft.name} onChange={(e) => changeDraft({ name: e.target.value })} />
            <button type="button" className={plain} data-template-save disabled={!dirty || !draft.name.trim() || !draft.text.trim()} onClick={() => void save()}>{t("common.save")}</button>
          </div>
          <textarea
            className={`${input} min-h-0 flex-1 resize-none font-mono text-xs leading-relaxed`}
            aria-label={t("template.text")}
            placeholder={t("template.text_placeholder", { open: "{{", close: "}}" })}
            spellCheck={false}
            wrap="off"
            value={draft.text}
            onChange={(e) => changeDraft({ text: e.target.value })}
          />
          <div className="flex max-h-16 flex-wrap items-center gap-1.5 overflow-y-auto text-xs">
            {params.length === 0 ? (
              <>
                <span className="text-slate-500">{t("template.no_variables")}</span>
                {!draft.text && <button type="button" className="text-sky-400 hover:underline" onClick={() => { changeDraft({ text: SAMPLE.text }); if (table.columns.length === 0) changeTable(toTable(parsePasted(SAMPLE.table))); }}>{t("template.sample")}</button>}
              </>
            ) : (
              params.map((p) => {
                const lacking = table.columns.length > 0 && result.noColumn.includes(p.name);
                return (
                  <span key={p.name} data-template-variable={lacking ? "missing" : "ok"} title={lacking ? t("template.no_column") : p.fallback !== null ? t("template.default", { value: p.fallback || "–" }) : undefined} className={`rounded-full border px-2 py-0.5 font-mono ${lacking ? "border-red-500 text-red-400" : "border-slate-700 text-slate-300"}`}>
                    {p.name}
                    {p.fallback !== null && <span className="text-slate-500">={p.fallback}</span>}
                  </span>
                );
              })
            )}
          </div>
          {result.broken && <p className="text-xs text-red-400">{t("template.broken", { text: result.broken })}</p>}
        </section>
        <TablePart table={table} result={result} onTable={changeTable} onError={setError} />
      </div>
    </Frame>
  );
}

function TablePart({ table, result, onTable, onError }: { table: Table; result: ReturnType<typeof generate>; onTable: (table: Table) => void; onError: (text: string | null) => void }) {
  const [file, setFile] = useState<{ path: string; sheets: string[]; sheet: string | null } | null>(null);
  const [cut, setCut] = useState(false);
  const nameAt = nameColumn(table.columns);

  async function read(path: string, sheet: string | null) {
    onError(null);
    try {
      const found = await api.templateReadTable(path, sheet);
      setFile({ path, sheets: found.sheets, sheet: found.sheet });
      setCut(found.cut);
      onTable(toTable(found.rows));
    } catch (err) {
      onError(errorText(err));
    }
  }
  async function choose() {
    const path = await open({ multiple: false, title: t("template.open_file"), filters: [{ name: "Excel, CSV", extensions: ["xlsx", "xls", "csv", "txt"] }] });
    if (typeof path === "string") await read(path, null);
  }
  const clear = () => {
    setFile(null);
    setCut(false);
    onTable(EMPTY_TABLE);
  };

  const notes = [
    ...(cut ? [t("template.cut")] : []),
    ...(result.doubled.length > 0 ? [t("template.doubled", { names: result.doubled.join(", ") })] : []),
    ...result.repeated.slice(0, 5).map((r) => t("template.repeated", { column: r.column, value: r.value, rows: r.rows.join(", ") })),
  ];
  const bad = result.configs.filter((c) => c.problems.length > 0);
  return (
    <section className="flex min-h-0 min-w-0 flex-col gap-2">
      <div className="flex items-center gap-2">
        <button type="button" className={plain} onClick={() => void choose()}>{t("template.open_file")}</button>
        {file && file.sheets.length > 1 && (
          <select className={input} style={{ width: "10rem" }} aria-label={t("template.sheet")} value={file.sheet ?? ""} onChange={(e) => void read(file.path, e.target.value)}>
            {file.sheets.map((name) => <option key={name} value={name}>{name}</option>)}
          </select>
        )}
        <span className="ml-auto text-xs text-slate-500">{table.columns.length > 0 && t("template.rows", { n: table.rows.length })}</span>
        {table.columns.length > 0 && <button type="button" className={quiet} onClick={clear}>{t("template.clear")}</button>}
      </div>
      {table.columns.length === 0 ? (
        <textarea
          className={`${input} min-h-0 flex-1 resize-none font-mono text-xs`}
          aria-label={t("template.paste")}
          placeholder={t("template.paste")}
          spellCheck={false}
          value=""
          onChange={(e) => onTable(toTable(parsePasted(e.target.value)))}
          onKeyDown={(e) => {
            // Only for pasting: a table typed letter by letter would be read too early.
            if (e.key.length === 1 && !e.ctrlKey && !e.metaKey) e.preventDefault();
          }}
        />
      ) : (
        <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-slate-800" data-template-table>
          <table className="w-full text-left text-xs">
            <thead className="sticky top-0 bg-slate-900">
              <tr>
                <th className="px-2 py-1 font-normal text-slate-500">#</th>
                {table.columns.map((column, i) => (
                  <th key={i} className={`whitespace-nowrap px-2 py-1 font-semibold ${result.unused.includes(column) ? "text-slate-500" : ""}`} title={result.unused.includes(column) ? t("template.unused") : i === nameAt ? t("template.name_column") : undefined}>
                    {column || "–"}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {table.rows.slice(0, 200).map((row, y) => (
                <tr key={y} className={`border-t border-slate-800 ${(result.configs[y]?.problems.length ?? 0) > 0 ? "bg-red-900/30" : ""}`} title={result.configs[y]?.problems.map(problemText).join("\n")}>
                  <td className="px-2 py-0.5 tabular-nums text-slate-500">{y + 1}</td>
                  {table.columns.map((_, x) => (
                    <td key={x} className={`max-w-48 truncate whitespace-nowrap px-2 py-0.5 font-mono ${row[x] === null ? "text-red-400" : ""}`}>{row[x] === null ? "?" : row[x]}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="max-h-24 space-y-0.5 overflow-y-auto text-xs" data-template-notes>
        {bad.slice(0, 5).map((config) => (
          <p key={config.row} className="text-red-400">{t("template.row", { n: config.row, name: config.name })}: {config.problems.map(problemText).join(" ")}</p>
        ))}
        {bad.length > 5 && <p className="text-red-400">{t("template.more", { n: bad.length - 5 })}</p>}
        {notes.map((text) => <p key={text} className="text-amber-400">{text}</p>)}
      </div>
    </section>
  );
}

function Results({ template, configs, copied, onCopied, onBack, onClose }: { template: string; configs: Config[]; copied: ReadonlySet<number>; onCopied: (row: number) => void; onBack: () => void; onClose: () => void }) {
  const [at, setAt] = useState(() => configs.find((c) => c.text !== null && !copied.has(c.row))?.row ?? configs[0]?.row ?? 1);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const shown = configs.find((c) => c.row === at);
  const ready = configs.filter((c) => c.text !== null);

  function copy(config: Config) {
    navigator.clipboard
      .writeText(config.text ?? "")
      .then(() => onCopied(config.row))
      .catch((err) => setMessage({ ok: false, text: errorText(err) }));
  }
  async function saveAll() {
    const folder = await open({ directory: true, title: t("template.choose_folder") });
    if (typeof folder !== "string") return;
    try {
      const names = await api.templateSaveFiles(folder, ready.map((c) => ({ name: fileNameOf(c.name), text: c.text! })));
      setMessage({ ok: true, text: t("template.files_saved", { n: names.length, folder }) });
    } catch (err) {
      setMessage({ ok: false, text: errorText(err) });
    }
  }

  return (
    <Frame
      title={t("template.result_title", { name: template })}
      onClose={onClose}
      side={<span className="text-xs tabular-nums text-slate-400">{t("template.copied_count", { done: copied.size, n: ready.length })}</span>}
      footer={
        <>
          <p className={`mr-auto min-w-0 flex-1 text-xs ${message ? (message.ok ? "text-emerald-400" : "select-text text-red-400") : "text-slate-500"}`} role={message ? "status" : undefined}>{message?.text ?? t("template.files_hint")}</p>
          <button type="button" className={quiet} onClick={onBack}>{t("template.back")}</button>
          <button type="button" className={plain} data-template-files disabled={ready.length === 0} onClick={() => void saveAll()}>{t("template.save_files", { n: ready.length })}</button>
          <button type="button" className={primary} data-template-copy disabled={!shown?.text} onClick={() => shown && copy(shown)}>{t("template.copy", { name: shown?.name ?? "" })}</button>
        </>
      }
    >
      <div className="flex min-h-0 flex-1 gap-3">
        <ul className="w-56 shrink-0 overflow-y-auto rounded-lg border border-slate-800 py-1 text-xs" data-template-list>
          {configs.map((config) => (
            <li key={config.row}>
              <button type="button" aria-current={config.row === at} className={`flex w-full items-center gap-2 px-3 py-1 text-left ${config.row === at ? "bg-slate-800" : "hover:bg-slate-800/60"}`} onClick={() => setAt(config.row)}>
                <span className={`min-w-0 flex-1 truncate ${config.text === null ? "text-red-400" : ""}`}>{config.name}</span>
                {config.text === null ? <span className="text-red-400">!</span> : copied.has(config.row) && <span className="text-emerald-400" title={t("common.copied")}>✓</span>}
              </button>
            </li>
          ))}
        </ul>
        {shown && shown.text !== null ? (
          <pre className="min-w-0 flex-1 select-text overflow-auto rounded-lg border border-slate-800 bg-slate-950 p-3 font-mono text-xs leading-relaxed" data-template-preview>{shown.text}</pre>
        ) : (
          <div className="flex-1 rounded-lg border border-slate-800 p-3 text-xs text-red-400" data-template-preview>
            {shown?.problems.map((problem) => <p key={problem.kind}>{problemText(problem)}</p>)}
            <p className="mt-1 text-slate-500">{t("template.no_text")}</p>
          </div>
        )}
      </div>
    </Frame>
  );
}
