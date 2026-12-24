import { useDeferredValue, useMemo, useState, type FormEvent, type ReactNode } from "react";
import { api, errorText, type SmartFolder, type Tree, type TreeNode } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { NodeIcon } from "../icons";
import { hasPart, smartHosts, togglePart } from "../smartFolder";
import { draftTags, type TagDraft } from "../tags";
import Movable from "./Movable";
import { input, PROTOCOLS } from "./nodeFields";
import TagInput from "./TagInput";

/** Hosts listed under the rule. */
const LISTED = 200;
/** Tags offered as buttons. */
const OFFERED = 24;

export function Dialog({ title, width, error, busy, disabled, submit, extra, onSubmit, onClose, children }: {
  title: string;
  width: string;
  error: string | null;
  busy: boolean;
  disabled?: boolean;
  /** Text of the main button instead of "Save". */
  submit?: string;
  /** Left of the buttons. */
  extra?: ReactNode;
  onSubmit: () => void;
  onClose: () => void;
  children: ReactNode;
}) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable as="form"
        className={`flex max-h-[88vh] ${width} flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-6 text-sm`}
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          if (!busy && !disabled) onSubmit();
        }}
      >
        <h2 className="truncate text-base font-semibold">{title}</h2>
        {children}
        {error && <p className="text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          {extra}
          <button type="button" onClick={onClose} className="rounded-md px-3 py-1.5 hover:bg-slate-800">
            {t("common.cancel_btn")}
          </button>
          <button type="submit" disabled={busy || disabled} className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50">
            {submit ?? t("common.save")}
          </button>
        </div>
      </Movable>
    </div>
  );
}

/** Create or change a smart folder; the hosts that fit are shown while the rule is typed. */
export function SmartFolderDialog({ tree, tags, folder, onSaved, onClose }: {
  tree: Tree;
  /** Tags in use, the most frequent first. */
  tags: string[];
  /** `null` = a new one. */
  folder: SmartFolder | null;
  onSaved: (list: SmartFolder[], id: string) => void;
  onClose: () => void;
}) {
  useLang();
  const [name, setName] = useState(folder?.name ?? "");
  const [query, setQuery] = useState(folder?.query ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const rule = useDeferredValue(query);
  const hosts = useMemo(() => smartHosts(tree, [rule])[0] ?? [], [tree, rule]);

  async function save() {
    setBusy(true);
    const id = folder?.id ?? crypto.randomUUID();
    try {
      onSaved(await api.smartFolderSave({ id, name: name.trim() || query.trim().slice(0, 80), query }), id);
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }
  const part = (text: string, label = text) => {
    const on = hasPart(query, text);
    return (
      <button
        key={text}
        type="button"
        aria-pressed={on}
        onClick={() => setQuery(togglePart(query, text))}
        className={`max-w-48 truncate rounded-full border px-2 py-0.5 text-xs ${on ? "border-sky-500 bg-sky-900/60 text-sky-200" : "border-slate-700 text-slate-300 hover:border-slate-500"}`}
      >
        {label}
      </button>
    );
  };
  return (
    <Dialog title={t(folder ? "smart.edit_title" : "smart.new")} width="w-[36rem]" error={error} busy={busy} disabled={!query.trim()} onSubmit={() => void save()} onClose={onClose}>
      <label className="block space-y-1">
        <span className="text-slate-400">{t("smart.rule")}</span>
        <input className={`${input} font-mono`} value={query} placeholder="ssh + #proxmox + 10.20.*" spellCheck={false} maxLength={500} autoFocus onChange={(e) => setQuery(e.target.value)} />
      </label>
      <div className="flex flex-wrap gap-1.5">
        {PROTOCOLS.map((p) => part(p, p.toUpperCase()))}
        {tags.slice(0, OFFERED).map((tag) => part(`#${tag}`))}
      </div>
      <p className="whitespace-pre-line text-xs text-slate-500">{t("smart.syntax")}</p>
      <label className="block space-y-1">
        <span className="text-slate-400">{t("editor.name")}</span>
        <input className={input} value={name} placeholder={query.trim() || t("smart.name_hint")} maxLength={80} onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="flex min-h-0 flex-col rounded-lg border border-slate-800">
        <p className="border-b border-slate-800 px-3 py-1.5 text-xs text-slate-400" role="status">{t("smart.matches", { n: hosts.length })}</p>
        <ul className="h-40 overflow-y-auto px-3 py-1.5 text-xs" data-smart-preview>
          {hosts.slice(0, LISTED).map((host) => (
            <li key={host.id} className="flex items-center gap-1.5 py-0.5">
              <NodeIcon icon={host.icon} protocol={host.protocol} isFolder={false} size={12} className="shrink-0 text-slate-400" />
              <span className="truncate">{host.name}</span>
              <span className="ml-auto shrink-0 font-mono text-slate-500">{host.host}</span>
            </li>
          ))}
          {hosts.length > LISTED && <li className="text-slate-500">+{hosts.length - LISTED}</li>}
        </ul>
      </div>
    </Dialog>
  );
}

/** Tags of one host or folder. */
export function TagDialog({ node, tags, onSaved, onClose }: { node: TreeNode; tags: string[]; onSaved: (tree: Tree) => void; onClose: () => void }) {
  useLang();
  const [draft, setDraft] = useState<TagDraft>({ tags: node.ownTags, text: "" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function save() {
    setBusy(true);
    try {
      onSaved(await api.setTags(node.id, draftTags(draft)));
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }
  return (
    <Dialog title={t("tags.title", { name: node.name })} width="w-[28rem]" error={error} busy={busy} onSubmit={() => void save()} onClose={onClose}>
      <TagInput value={draft} onChange={setDraft} known={tags} inherited={node.tags.filter((tag) => !node.ownTags.includes(tag))} autoFocus />
      <p className="text-xs text-slate-500">{t(node.isFolder ? "tags.folder_hint" : "tags.host_hint")}</p>
    </Dialog>
  );
}
