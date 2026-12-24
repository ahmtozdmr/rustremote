import { useState } from "react";
import { api, confirmDelete, errorText, type Layout, type TreeNode, type Workspace } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { t, useLang } from "../i18n";
import { NodeIcon } from "../icons";
import { filterLayout, workspaceNamed } from "../workspaces";
import { input } from "./nodeFields";
import { Dialog } from "./SmartFolderDialogs";

interface Props {
  /** `null` = a new one from the open tabs. */
  workspace: Workspace | null;
  list: Workspace[];
  /** The tabs open now. */
  current: Layout;
  /** Open tabs that belong to no saved host. */
  unsaved: number;
  nodes: Map<string, TreeNode>;
  onSaved: (list: Workspace[]) => void;
  onClose: () => void;
}

const badge = "shrink-0 rounded bg-slate-800 px-1 text-[10px] font-semibold leading-4 text-slate-400";

/** Name a set of tabs, or change one that has a name. */
export default function WorkspaceDialog({ workspace, list, current, unsaved, nodes, onSaved, onClose }: Props) {
  useLang();
  const [name, setName] = useState(workspace?.name ?? "");
  const [layout, setLayout] = useState(workspace?.layout ?? current);
  /** The list shows the open tabs, not what was stored. */
  const [fromTabs, setFromTabs] = useState(!workspace);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const same = workspaceNamed(list, name);
  const replaces = !workspace && same ? same : null;
  const taken = !!workspace && !!same && same.id !== workspace.id;

  async function change(action: () => Promise<Workspace[]>) {
    setBusy(true);
    setError(null);
    try {
      onSaved(await action());
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }
  // Hosts deleted meanwhile go with the next save.
  const usable = filterLayout(layout, (tab) => nodes.has(tab.node));
  const save = () => change(() => api.workspaceSave({ id: (workspace ?? replaces)?.id ?? crypto.randomUUID(), name, layout: usable }));

  async function remove(known: Workspace) {
    if (await confirmDelete(t("workspace.delete_confirm", { name: known.name }))) await change(() => api.workspaceDelete(known.id));
  }

  const row = (at: number) => {
    const tab = layout.tabs[at]!;
    const node = nodes.get(tab.node);
    const split = layout.splits.find((s) => s.first === at || s.second === at);
    const other = split && nodes.get(layout.tabs[split.first === at ? split.second : split.first]!.node);
    const title = node?.name ?? t("workspace.deleted_host");
    return (
      <li key={at} className="flex h-7 items-center gap-1.5">
        {node && <NodeIcon icon={node.icon} protocol={node.protocol} size={13} className="shrink-0 text-slate-400" />}
        <span className={`truncate ${node ? "" : "text-slate-500 line-through"}`}>{title}</span>
        {tab.management && <span className={badge}>{t("workspace.page")}</span>}
        {tab.sftp && <span className={badge}>SFTP</span>}
        {split && other && (
          <span className="flex min-w-0 items-center gap-1 text-xs text-slate-500">
            <ChromeIcon name={split.direction === "row" ? "splitRow" : "splitColumn"} size={12} />
            <span className="truncate">{t(split.direction === "row" ? "workspace.beside" : "workspace.stacked", { name: other.name })}</span>
          </span>
        )}
        <button
          type="button"
          className="ml-auto h-6 w-6 shrink-0 rounded text-slate-500 hover:bg-slate-700 hover:text-red-400"
          title={t("workspace.leave_out", { name: title })}
          aria-label={t("workspace.leave_out", { name: title })}
          onClick={() => setLayout((now) => filterLayout(now, (_, i) => i !== at))}
        >
          ×
        </button>
      </li>
    );
  };
  return (
    <Dialog
      title={t(workspace ? "workspace.edit_title" : "workspace.save_title")}
      width="w-[30rem]"
      error={error}
      busy={busy}
      disabled={!name.trim() || taken || usable.tabs.length === 0}
      submit={replaces ? t("workspace.replace") : undefined}
      extra={
        workspace && (
          <button type="button" disabled={busy} className="mr-auto rounded-md px-3 py-1.5 text-red-400 hover:bg-slate-800 disabled:opacity-50" onClick={() => void remove(workspace)}>
            {t("menu.delete")}
          </button>
        )
      }
      onSubmit={() => void save()}
      onClose={onClose}
    >
      <label className="block space-y-1">
        <span className="text-slate-400">{t("editor.name")}</span>
        <input className={input} value={name} placeholder={t("workspace.name_example")} maxLength={80} spellCheck={false} autoFocus onChange={(e) => setName(e.target.value)} />
      </label>
      {(replaces || taken) && (
        <p className="text-xs text-amber-400" role="status">
          {t(taken ? "workspace.name_taken" : "workspace.will_replace", { name: same?.name ?? "" })}
        </p>
      )}
      <div className="flex min-h-0 flex-col rounded-lg border border-slate-800">
        <p className="flex items-center border-b border-slate-800 px-3 py-1.5 text-xs text-slate-400">
          <span className="mr-auto">{t("workspace.tabs", { n: usable.tabs.length })}</span>
          {!fromTabs && (
            <button
              type="button"
              className="text-sky-400 hover:underline disabled:opacity-40 disabled:hover:no-underline"
              disabled={current.tabs.length === 0}
              onClick={() => {
                setLayout(current);
                setFromTabs(true);
              }}
            >
              {t("workspace.take_open")}
            </button>
          )}
        </p>
        <ul className="max-h-64 min-h-16 overflow-y-auto px-3 py-1.5" data-workspace-tabs>
          {layout.tabs.map((_, at) => row(at))}
        </ul>
      </div>
      {fromTabs && unsaved > 0 && <p className="text-xs text-slate-500">{t("workspace.unsaved", { n: unsaved })}</p>}
      <p className="text-xs text-slate-500">{t("workspace.hint")}</p>
    </Dialog>
  );
}
