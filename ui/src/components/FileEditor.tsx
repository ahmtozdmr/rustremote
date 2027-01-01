import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { defaultKeymap, history, historyKeymap, indentLess, indentMore } from "@codemirror/commands";
import { highlightSelectionMatches, openSearchPanel, search, searchKeymap } from "@codemirror/search";
import { EditorState, type Text } from "@codemirror/state";
import { drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers } from "@codemirror/view";
import { ask } from "@tauri-apps/plugin-dialog";
import { errorText, formatBytes, isAppError, type LineEnding, type RemoteText, type SavedText } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { withKeys } from "../mac";
import Movable from "./Movable";
import CopyButton from "./CopyButton";

/** Text that is not on the server yet. */
export interface Draft {
  content: string;
  lineEnding: LineEnding;
}

/** Password null: tried without one, as some servers ask for none. */
export interface Sudo {
  password: string | null;
}

interface Props {
  /** Name of the tab the file belongs to. */
  title: string;
  path: string;
  file: RemoteText;
  /** Edits kept from before the vault was locked. */
  draft: Draft | null;
  fontFamily: string;
  fontSize: number;
  /**
   * Fails with `file_modified` when the server no longer has version `expected`; null overwrites.
   * With `sudo` it is written as root.
   */
  onSave: (content: string, lineEnding: LineEnding, expected: string | null, sudo: Sudo | null) => Promise<SavedText>;
  /** Reads the file again. */
  onReload: () => Promise<RemoteText>;
  /** Lets the app ask for unsaved edits before it closes or locks. */
  draftRef: React.RefObject<(() => Draft | null) | null>;
  onClose: () => void;
}

const INDENT = "  ";
const SAVED_NOTE_MS = 2500;

/** Colours come from the theme variables, so a theme change needs no new editor. */
const look = EditorView.theme(
  {
    "&": { height: "100%", color: "var(--color-slate-200)", backgroundColor: "var(--color-slate-950)" },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "inherit", lineHeight: "1.5" },
    // The page switches text selection off, which would also stop typing in WebKit.
    ".cm-content": { userSelect: "text", WebkitUserSelect: "text", caretColor: "var(--color-slate-100)" },
    ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--color-slate-100)" },
    ".cm-gutters": { backgroundColor: "var(--color-slate-900)", color: "var(--color-slate-500)", borderRight: "1px solid var(--color-slate-800)" },
    ".cm-activeLine": { backgroundColor: "color-mix(in srgb, var(--color-slate-700) 25%, transparent)" },
    ".cm-activeLineGutter": { backgroundColor: "var(--color-slate-800)", color: "var(--color-slate-200)" },
    ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": {
      backgroundColor: "color-mix(in srgb, var(--color-sky-500) 35%, transparent)",
    },
    ".cm-selectionMatch": { backgroundColor: "color-mix(in srgb, var(--color-sky-500) 18%, transparent)" },
    ".cm-searchMatch": { backgroundColor: "color-mix(in srgb, var(--color-amber-400) 35%, transparent)" },
    ".cm-searchMatch-selected": { backgroundColor: "color-mix(in srgb, var(--color-amber-400) 70%, transparent)" },
    ".cm-panels": { backgroundColor: "var(--color-slate-900)", color: "var(--color-slate-300)", fontFamily: '"Segoe UI", system-ui, sans-serif' },
    ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--color-slate-800)" },
    ".cm-panel.cm-search": { padding: "6px 28px 6px 8px" },
    ".cm-panel.cm-search [name=close]": { color: "var(--color-slate-400)", fontSize: "16px", right: "8px", top: "6px" },
    ".cm-textfield": { backgroundColor: "var(--color-slate-950)", color: "var(--color-slate-200)", border: "1px solid var(--color-slate-700)", borderRadius: "4px", padding: "2px 6px" },
    ".cm-button": { backgroundImage: "none", backgroundColor: "var(--color-slate-800)", color: "var(--color-slate-200)", border: "1px solid var(--color-slate-700)", borderRadius: "4px" },
    ".cm-button:active": { backgroundImage: "none", backgroundColor: "var(--color-slate-700)" },
  },
  { dark: true },
);

/** Texts of the search bar, by the names CodeMirror uses. */
function phrases(): Record<string, string> {
  return {
    Find: t("fileedit.find"),
    Replace: t("fileedit.replace_with"),
    next: t("fileedit.next"),
    previous: t("fileedit.previous"),
    all: t("fileedit.select_all"),
    "match case": t("fileedit.match_case"),
    regexp: t("fileedit.regexp"),
    "by word": t("fileedit.by_word"),
    replace: t("fileedit.replace"),
    "replace all": t("fileedit.replace_all"),
    close: t("common.close"),
    "current match": t("fileedit.current_match"),
    "on line": t("fileedit.on_line"),
    "replaced match on line $": t("fileedit.replaced_one"),
    "replaced $ matches": t("fileedit.replaced_all"),
    "Go to line": t("fileedit.go_to_line"),
    go: t("fileedit.go"),
  };
}

/** Editor window for a small remote text file. Edits stay until they are saved or thrown away on purpose. */
export default function FileEditor({ title, path, file, draft, fontFamily, fontSize, onSave, onReload, draftRef, onClose }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  /** What the server has; null when that is unknown because writing broke off. */
  const saved = useRef<{ doc: Text; lineEnding: LineEnding } | null>(null);
  /** Version on the server as far as known; null when our own writing broke off there. */
  const version = useRef<string | null>(file.version);
  /** Someone else changed the file: the person decides which text stays. */
  const [conflict, setConflict] = useState(false);
  const [lineEnding, setLineEnding] = useState<LineEnding>(draft?.lineEnding ?? file.lineEnding);
  const [mixed, setMixed] = useState(file.mixed);
  const [size, setSize] = useState(file.size);
  const [changed, setChanged] = useState(draft !== null);
  const [cursor, setCursor] = useState({ line: 1, column: 1 });
  const [state, setState] = useState<"idle" | "saving" | "saved">("idle");
  const [reloading, setReloading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** This file is saved with sudo from now on; gone when the editor closes. */
  const sudo = useRef<Sudo | null>(null);
  const [sudoOn, setSudoOn] = useState(false);
  /** `offer`: the login user may not write the file. `ask`: sudo wants a password. */
  const [sudoStep, setSudoStep] = useState<"offer" | "ask" | null>(null);
  const [password, setPassword] = useState("");

  const dirty = changed || lineEnding !== (saved.current?.lineEnding ?? file.lineEnding);
  const now = useRef({ dirty, mixed, lineEnding, saving: false });
  now.current = { ...now.current, dirty, mixed, lineEnding };

  const compare = useCallback(() => {
    if (view.current) setChanged(!saved.current || !view.current.state.doc.eq(saved.current.doc));
  }, []);

  /** What the last save was asked to do, for the retry with sudo. */
  const overwriting = useRef(false);
  const save = useCallback(async (overwrite = false) => {
    overwriting.current = overwrite;
    const editor = view.current;
    if (!editor || now.current.saving || !(now.current.dirty || now.current.mixed)) return;
    const { doc } = editor.state;
    const ending = now.current.lineEnding;
    now.current.saving = true;
    setState("saving");
    setError(null);
    setConflict(false);
    try {
      const result = await onSave(doc.toString(), ending, overwrite ? null : version.current, sudo.current);
      // Typed meanwhile: the comparison keeps those edits marked as unsaved.
      saved.current = { doc, lineEnding: ending };
      version.current = result.version;
      setSize(result.size);
      setMixed(false);
      setSudoStep(null);
      setSudoOn(sudo.current !== null);
      setState("saved");
    } catch (err) {
      const code = isAppError(err) ? err.code : "";
      if (code === "file_incomplete") {
        saved.current = null;
        version.current = null;
      }
      const lost = ["disconnected", "session_not_found"].includes(code);
      if (code === "file_write_denied") setSudoStep("offer");
      if (code === "sudo_password_needed" || code === "sudo_wrong_password") {
        sudo.current = null;
        setSudoStep("ask");
      } else if (code === "sudo_failed") {
        // Not remembered: the normal way may work again, or another password.
        sudo.current = null;
        setSudoOn(false);
        setSudoStep("offer");
      }
      if (code === "file_modified") setConflict(true);
      else if (code === "sudo_password_needed") setError(null);
      else setError(lost ? `${errorText(err)}\n${t("fileedit.lost_hint")}` : errorText(err));
      setState("idle");
    } finally {
      now.current.saving = false;
      compare();
    }
  }, [onSave, compare]);
  /** Take over what the server has now; undo brings the own text back. */
  const reload = async () => {
    const editor = view.current;
    if (!editor || now.current.saving) return;
    now.current.saving = true;
    setError(null);
    setReloading(true);
    try {
      const fresh = await onReload();
      if (view.current !== editor) return;
      const doc = editor.state.toText(fresh.content);
      saved.current = { doc, lineEnding: fresh.lineEnding };
      version.current = fresh.version;
      setSize(fresh.size);
      setMixed(fresh.mixed);
      setLineEnding(fresh.lineEnding);
      setConflict(false);
      editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: doc }, selection: { anchor: 0 }, scrollIntoView: true });
      editor.focus();
    } catch (err) {
      setError(errorText(err));
    } finally {
      now.current.saving = false;
      setReloading(false);
      compare();
    }
  };
  const saveRef = useRef(save);
  saveRef.current = save;

  useEffect(() => {
    if (!host.current) return;
    const create = (doc: string) =>
      EditorState.create({
        doc,
        extensions: [
          lineNumbers(),
          highlightActiveLineGutter(),
          highlightActiveLine(),
          highlightSpecialChars(),
          highlightSelectionMatches(),
          drawSelection(),
          history(),
          search({ top: true }),
          EditorState.phrases.of(phrases()),
          EditorView.contentAttributes.of({ "aria-label": path }),
          keymap.of([
            {
              key: "Tab",
              run: (target) => {
                if (target.state.selection.ranges.some((range) => !range.empty)) return indentMore(target);
                target.dispatch(target.state.replaceSelection(INDENT), { scrollIntoView: true, userEvent: "input" });
                return true;
              },
              shift: indentLess,
            },
            ...searchKeymap,
            ...historyKeymap,
            ...defaultKeymap,
          ]),
          look,
          EditorView.updateListener.of((update) => {
            if (update.docChanged) {
              compare();
              setState((s) => (s === "saved" ? "idle" : s));
            }
            if (update.docChanged || update.selectionSet) {
              const { head } = update.state.selection.main;
              const line = update.state.doc.lineAt(head);
              setCursor({ line: line.number, column: head - line.from + 1 });
            }
          }),
        ],
      });
    const original = create(file.content);
    saved.current = { doc: original.doc, lineEnding: file.lineEnding };
    const editor = new EditorView({ parent: host.current, state: draft ? create(draft.content) : original });
    view.current = editor;
    editor.focus();
    return () => {
      view.current = null;
      editor.destroy();
    };
    // One editor per opened file; the props belong to that file.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    draftRef.current = () => {
      const editor = view.current;
      const { dirty, saving, lineEnding } = now.current;
      return editor && (dirty || saving) ? { content: editor.state.doc.toString(), lineEnding } : null;
    };
    return () => {
      draftRef.current = null;
    };
  }, [draftRef]);

  useEffect(() => {
    if (state !== "saved") return;
    const timer = window.setTimeout(() => setState("idle"), SAVED_NOTE_MS);
    return () => window.clearTimeout(timer);
  }, [state]);

  const asking = useRef(false);
  const requestClose = async () => {
    if (asking.current) return;
    if (now.current.dirty || now.current.saving) {
      asking.current = true;
      try {
        const ok = await ask(t("fileedit.discard_confirm", { path }), {
          title: "RustRemote",
          kind: "warning",
          okLabel: t("fileedit.discard"),
          cancelLabel: t("common.cancel"),
        });
        if (!ok) {
          view.current?.focus();
          return;
        }
      } finally {
        asking.current = false;
      }
    }
    onClose();
  };
  useLayer(ESC.dialog, () => void requestClose());

  // Also while a button of the window has the focus.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const key = e.key.toLowerCase();
      const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey;
      if (ctrl && !e.shiftKey && key === "s") {
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat) void saveRef.current();
      } else if (ctrl && !e.shiftKey && key === "f") {
        e.preventDefault();
        e.stopPropagation();
        if (view.current) openSearchPanel(view.current);
      } else if (key === "f5" || (ctrl && key === "r")) {
        // Reloading the page would throw the edits away.
        e.preventDefault();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const font = useMemo(() => ({ fontFamily, fontSize }), [fontFamily, fontSize]);
  const button = "rounded border border-slate-700 px-2.5 py-1 text-xs text-slate-300 hover:bg-slate-800";
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-6">
      <Movable role="dialog" aria-modal="true" aria-label={t("fileedit.title")} className="flex h-full max-h-[56rem] w-full max-w-6xl flex-col overflow-hidden rounded-lg border border-slate-700 bg-slate-900 shadow-xl">
        <div data-title className="flex shrink-0 items-center gap-2 border-b border-slate-800 px-3 py-2">
          <div className="mr-auto min-w-0">
            <h2 className="flex items-center gap-1.5 text-sm font-semibold text-slate-200">
              <span className="select-text truncate font-mono" title={path}>{path}</span>
              {dirty && (
                <span role="img" aria-label={t("fileedit.unsaved")} title={t("fileedit.unsaved")} className="shrink-0 text-base leading-none text-amber-400">
                  •
                </span>
              )}
            </h2>
            <p className="truncate text-[11px] text-slate-500">{title}</p>
          </div>
          <span role="status" className={`shrink-0 text-xs ${state === "saved" ? "text-emerald-400" : "text-slate-400"}`}>
            {state === "saving" ? t("fileedit.saving") : state === "saved" ? t("fileedit.saved") : ""}
          </span>
          <div role="group" aria-label={t("fileedit.line_ending")} title={t("fileedit.line_ending")} className="flex shrink-0 overflow-hidden rounded border border-slate-700 text-[11px] font-semibold">
            {(["lf", "crlf"] as const).map((ending) => (
              <button
                key={ending}
                type="button"
                aria-pressed={lineEnding === ending}
                className={`px-2 py-1 ${lineEnding === ending ? "bg-sky-600 text-white" : "text-slate-400 hover:bg-slate-800"}`}
                onClick={() => {
                  setLineEnding(ending);
                  view.current?.focus();
                }}
              >
                {ending.toUpperCase()}
              </button>
            ))}
          </div>
          <button type="button" className={button} title={withKeys("Ctrl+F")} onClick={() => view.current && openSearchPanel(view.current)}>
            {t("fileedit.search")}
          </button>
          <button
            type="button"
            className="rounded bg-sky-600 px-3 py-1 text-xs font-medium text-white hover:bg-sky-500 disabled:opacity-40"
            title={withKeys("Ctrl+S")}
            disabled={state === "saving" || !(dirty || mixed)}
            onClick={() => {
              void save();
              view.current?.focus();
            }}
          >
            {t("common.save")}
          </button>
          <button type="button" className="px-1 text-lg leading-none text-slate-400 hover:text-slate-100" title={t("common.close")} aria-label={t("common.close")} onClick={() => void requestClose()}>
            ×
          </button>
        </div>
        {error && (
          <div role="alert" className="flex shrink-0 items-start gap-2 bg-red-950 px-3 py-1.5 text-sm text-red-300">
            <span className="mr-auto max-h-32 select-text overflow-auto whitespace-pre-wrap break-words">{error}</span>
            <CopyButton text={error} />
            <button type="button" title={t("common.close")} aria-label={t("common.close")} onClick={() => setError(null)}>×</button>
          </div>
        )}
        {sudoStep && (
          <form
            className="flex shrink-0 flex-wrap items-center gap-2 bg-slate-800/60 px-3 py-1.5 text-sm text-slate-300"
            onSubmit={(e) => {
              e.preventDefault();
              sudo.current = { password: sudoStep === "ask" ? password : null };
              setPassword("");
              void save(overwriting.current);
            }}
          >
            {sudoStep === "ask" && (
              <>
                <label className="flex items-center gap-2">
                  {t("fileedit.sudo_password")}
                  <input
                    autoFocus
                    type="password"
                    autoComplete="off"
                    className="w-56 rounded bg-slate-950 px-2 py-1 text-xs outline-none ring-1 ring-slate-700 focus:ring-sky-500"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                  />
                </label>
                <span className="mr-auto text-xs text-slate-500">{t("fileedit.sudo_hint")}</span>
              </>
            )}
            <button type="submit" className={button} disabled={state === "saving" || (sudoStep === "ask" && !password)}>
              {t("fileedit.sudo_save")}
            </button>
            <button
              type="button"
              className={button}
              onClick={() => {
                setSudoStep(null);
                setPassword("");
                view.current?.focus();
              }}
            >
              {t("common.cancel")}
            </button>
          </form>
        )}
        {conflict && (
          <div role="alert" className="flex shrink-0 flex-wrap items-center gap-2 bg-amber-500/15 px-3 py-1.5 text-sm text-amber-400">
            <span className="mr-auto min-w-64 flex-1">{t("error.file_modified")}</span>
            <button type="button" className={button} title={t("fileedit.reload_hint")} disabled={reloading} onClick={() => void reload()}>
              {t(reloading ? "fileedit.reloading" : "fileedit.reload")}
            </button>
            <button
              type="button"
              className={button}
              disabled={reloading}
              onClick={() => {
                void save(true);
                view.current?.focus();
              }}
            >
              {t("fileedit.overwrite")}
            </button>
            <button
              type="button"
              className={button}
              onClick={() => {
                setConflict(false);
                view.current?.focus();
              }}
            >
              {t("common.cancel")}
            </button>
          </div>
        )}
        {mixed && <p className="shrink-0 bg-amber-500/10 px-3 py-1 text-xs text-amber-400">{t("fileedit.mixed", { ending: lineEnding.toUpperCase() })}</p>}
        <div ref={host} className="min-h-0 flex-1 overflow-hidden" style={font} />
        <div className="flex shrink-0 items-center gap-4 border-t border-slate-800 px-3 py-1 text-[11px] tabular-nums text-slate-500">
          <span>{t("fileedit.position", cursor)}</span>
          <span>{formatBytes(size)}</span>
          <span>UTF-8</span>
          {sudoOn && <span className="text-amber-400">{t("fileedit.sudo_on")}</span>}
        </div>
      </Movable>
    </div>
  );
}
