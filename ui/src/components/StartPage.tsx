import { useEffect, useMemo, useState } from "react";
import type { RecentEntry, Tree, TreeNode, Workspace } from "../api";
import { ChromeIcon } from "../chromeIcons";
import { tone } from "../colors";
import { allChecked, canCheck, hostSum, reachLevel, type HostState } from "../hostCheck";
import { getLang, t, useLang } from "../i18n";
import { withKeys } from "../mac";
import { NodeIcon } from "../icons";
import { boardRows, timeAgo } from "../startPage";
import WorkspaceButtons from "./WorkspaceButtons";

/** Folders with more hosts get a bar instead of a lamp for each host. */
const MAX_LAMPS = 40;
const MAX_TROUBLED = 8;
const LEVELS = ["online", "service", "down"] as const;

interface Props {
  /** Of the app; empty until it has answered. */
  version: string;
  tree: Tree;
  /** Newest first. */
  recent: RecentEntry[];
  workspaces: Workspace[];
  hostStatus: Record<string, HostState>;
  /** Progress of a check of many hosts. */
  checking: { done: number; total: number } | null;
  /** Check all hosts, or stop that. */
  onCheck: () => void;
  onOpen: (node: TreeNode) => void;
  onWorkspace: (workspace: Workspace) => void;
  /** Show a host's place in the tree. */
  onReveal: (id: string) => void;
  onSearch: () => void;
  onQuick: () => void;
  onNew: () => void;
  onImport: () => void;
  /** Import from Proxmox, VMware or Nutanix. */
  onVirtual: () => void;
}

/** The sign of the start-up screen, drawn once more and not animated, with the version in the empty strip below it. */
function Sign({ version }: { version: string }) {
  return (
    <div className="relative h-[92px] w-[92px] shrink-0">
      <svg className="start-sign h-full w-full" viewBox="24 24 464 464" aria-hidden="true">
        <g className="tube-accent">
          <polyline points="112,176 204,256 112,336" />
          <path d="M300 136A160 160 0 0 1 432 236" />
        </g>
        <g className="tube-ice">
          <path d="M244 340H330" />
          <path d="M300 210A86 86 0 0 1 386 296" />
        </g>
      </svg>
      {version && <span className="absolute inset-x-0 bottom-0 text-center text-xs leading-4 tabular-nums text-slate-400" data-start-version>v{version}</span>}
    </div>
  );
}

/** Shown while no tab is in front: search, the last hosts, and how all hosts are doing. */
export default function StartPage({ version, tree, recent, workspaces, hostStatus, checking, onCheck, onOpen, onWorkspace, onReveal, onSearch, onQuick, onNew, onImport, onVirtual }: Props) {
  useLang();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  const rows = useMemo(() => boardRows(tree), [tree]);
  const hosts = useMemo(() => tree.nodes.filter((n) => !n.isFolder), [tree]);
  const last = useMemo(() => {
    const byId = new Map(tree.nodes.map((n) => [n.id, n]));
    return recent.flatMap(({ nodeId, connectedAt }) => {
      const node = byId.get(nodeId);
      return node && !node.isFolder ? [{ node, connectedAt }] : [];
    });
  }, [tree, recent]);

  const known = (id: string) => {
    const state = hostStatus[id];
    return state && state !== "checking" ? state : null;
  };
  const level = (id: string) => {
    const state = known(id);
    return state ? reachLevel(state.state) : "unknown";
  };
  const reason = (id: string) => t(known(id) ? `reach.${known(id)!.state}` : "tree.unchecked");
  const all = hostSum(hosts, hostStatus);
  const troubled = [...hosts.filter((n) => level(n.id) === "down"), ...hosts.filter((n) => level(n.id) === "service")];

  if (hosts.length === 0) {
    return (
      <div className="start-page flex h-full flex-col items-center justify-center gap-6 overflow-y-auto p-8 text-center">
        <Sign version={version} />
        <div>
          <h1 className="text-lg font-semibold text-slate-100">{t("start.empty_title")}</h1>
          <p className="mt-1 max-w-md text-sm text-slate-400">{t("start.empty_text")}</p>
        </div>
        <div className="flex flex-wrap justify-center gap-2 text-sm">
          <button type="button" className="rounded-md bg-sky-700 px-4 py-2 text-white hover:bg-sky-600" onClick={onNew}>{t("palette.new_conn")}</button>
          <button type="button" className="rounded-md border border-slate-700 px-4 py-2 hover:bg-slate-800" onClick={onImport}>{t("start.empty_import")}</button>
          <button type="button" className="rounded-md border border-slate-700 px-4 py-2 hover:bg-slate-800" onClick={onVirtual}>{t("virtual.title")}</button>
        </div>
        <button type="button" className="text-[13px] text-sky-400 hover:underline" onClick={onQuick}>{t("start.quick")}</button>
      </div>
    );
  }

  return (
    <div className="start-page @container h-full overflow-y-auto">
      <div className="mx-auto flex min-h-full max-w-[860px] flex-col justify-center gap-9 px-8 py-8">
        <div className="flex items-center gap-7">
          <span className="hidden @lg:block"><Sign version={version} /></span>
          <div className="min-w-0 flex-1">
            <button
              type="button"
              className="flex h-12 w-full items-center gap-3 rounded-lg border border-slate-700 bg-slate-900 px-4 text-left text-[15px] text-slate-400 hover:border-slate-600 hover:text-slate-300"
              onClick={onSearch}
            >
              <ChromeIcon name="search" size={18} />
              <span className="truncate">{t("start.search")}</span>
              <kbd className="ml-auto shrink-0 rounded bg-slate-800 px-1.5 font-sans text-[11px] leading-5">{withKeys("Ctrl+K")}</kbd>
            </button>
            <button type="button" className="mt-2 px-1 text-[13px] text-sky-400 hover:underline" onClick={onQuick}>{t("start.quick")}</button>
          </div>
        </div>
        <WorkspaceButtons workspaces={workspaces} className="max-h-40" onOpen={onWorkspace} />
        <div className="grid gap-x-12 gap-y-8 @2xl:grid-cols-[1.25fr_1fr]">
          <section className="min-w-0">
            <h2 className="mb-2 text-[13px] font-semibold text-slate-300">{t("start.recent")}</h2>
            {last.length === 0 && <p className="text-[13px] text-slate-500">{t("start.recent_none")}</p>}
            {last.map(({ node, connectedAt }) => (
              <button
                key={node.id}
                type="button"
                data-start-host={node.id}
                className="flex h-9 w-full items-center gap-3 rounded-md px-2 text-left hover:bg-slate-800"
                title={reason(node.id)}
                onClick={() => onOpen(node)}
              >
                <span className="h-5 w-[3px] shrink-0 rounded-full bg-slate-700" style={{ backgroundColor: tone(node.color) ?? undefined }} />
                <NodeIcon icon={node.icon} protocol={node.protocol} size={17} className="text-slate-400" />
                <span className="min-w-0 truncate text-sm">{node.name}</span>
                {node.host !== node.name && <span className="min-w-0 flex-1 truncate text-xs tabular-nums text-slate-500">{node.host}</span>}
                <span className="ml-auto shrink-0 text-xs text-slate-500">{timeAgo(connectedAt, now, getLang())}</span>
              </button>
            ))}
          </section>
          <section className="min-w-0">
            <h2 className="mb-3 flex gap-2 text-[13px] font-semibold text-slate-300">
              {t("start.status")}
              <span className="ml-auto font-normal tabular-nums text-slate-500">{allChecked(all) ? t("start.online", { n: all.online, total: all.total }) : t("tree.host_count", { n: all.total })}</span>
              {hosts.some(canCheck) && (
                <button type="button" className="font-normal tabular-nums text-sky-400 hover:underline" onClick={onCheck}>
                  {checking ? t("hostcheck.stop", { n: checking.done, total: checking.total }) : t("hostcheck.now")}
                </button>
              )}
            </h2>
            <div className="flex flex-col gap-3">
              {rows.map(({ folder, hosts: own }) => {
                const sum = hostSum(own, hostStatus);
                return (
                  <div key={folder?.id ?? ""} className="flex items-start gap-3">
                    <span className="w-24 shrink-0 truncate text-[13px] leading-4 text-slate-400" title={folder?.name}>{folder?.name ?? t("start.loose")}</span>
                    {own.length > MAX_LAMPS ? (
                      <span className="flex min-w-0 flex-1 items-center gap-2">
                        <span className="flex h-2 min-w-0 flex-1 gap-0.5 overflow-hidden rounded-full bg-slate-800" title={LEVELS.filter((l) => sum[l] > 0).map((l) => t(`tree.sum_${l}`, { n: sum[l], total: sum.total })).join("\n")}>
                          {LEVELS.map((l) => sum[l] > 0 && <span key={l} data-level={l} className="lamp-bar h-full" style={{ width: `${(100 * sum[l]) / sum.total}%` }} />)}
                        </span>
                        <span className="shrink-0 text-[11px] leading-4 tabular-nums text-slate-500">{allChecked(sum) ? `${sum.online}/${sum.total}` : sum.total}</span>
                      </span>
                    ) : (
                      <span className="flex min-w-0 flex-1 flex-wrap gap-1.5">
                        {own.map((node) => (
                          <button
                            key={node.id}
                            type="button"
                            data-level={level(node.id)}
                            className="lamp h-4 w-[9px] rounded-[3px]"
                            title={`${node.name}\n${reason(node.id)}`}
                            aria-label={`${node.name}: ${reason(node.id)}`}
                            onClick={() => onOpen(node)}
                          />
                        ))}
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
            {troubled.length > 0 && (
              <div className="mt-4 border-t border-slate-800 pt-3" data-troubled>
                <h3 className="mb-1 text-[13px] text-slate-400">{t("start.trouble")}</h3>
                {troubled.slice(0, MAX_TROUBLED).map((node) => (
                  <button
                    key={node.id}
                    type="button"
                    className="-mx-1.5 flex h-7 w-[calc(100%+0.75rem)] items-center gap-2 rounded px-1.5 text-left text-[13px] hover:bg-slate-800"
                    title={`${reason(node.id)}\n${t("palette.reveal")}`}
                    onClick={() => onReveal(node.id)}
                  >
                    <span data-level={level(node.id)} className="lamp h-3 w-[7px] shrink-0 rounded-[2px]" />
                    <span className="truncate">{node.name}</span>
                    <span className="ml-auto shrink-0 text-xs text-slate-500">{t(`reach.short.${known(node.id)!.state}`)}</span>
                  </button>
                ))}
                {troubled.length > MAX_TROUBLED && <p className="mt-1 text-xs text-slate-500">{t("start.trouble_more", { n: troubled.length - MAX_TROUBLED })}</p>}
              </div>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
