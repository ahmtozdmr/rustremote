import type { Workspace } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { t } from "../i18n";

/** The named workspaces as buttons, while no tab is in front. */
export default function WorkspaceButtons({ workspaces, className, onOpen }: { workspaces: Workspace[]; className: string; onOpen: (workspace: Workspace) => void }) {
  if (workspaces.length === 0) return null;
  return (
    <div className={`flex flex-wrap gap-2 overflow-y-auto ${className}`} role="group" aria-label={t("workspace.menu")}>
      {workspaces.map((workspace) => (
        <button
          key={workspace.id}
          type="button"
          className="flex items-center gap-2 rounded-md border border-slate-700 px-3 py-1.5 text-sm text-slate-300 hover:border-sky-600 hover:bg-slate-900"
          onClick={() => onOpen(workspace)}
        >
          <ChromeIcon name="workspaces" size={14} />
          <span className="max-w-56 truncate">{workspace.name}</span>
          <span className="text-xs text-slate-500">{t("workspace.tabs", { n: workspace.layout.tabs.length })}</span>
        </button>
      ))}
    </div>
  );
}
