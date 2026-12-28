import { useEffect, useMemo, useRef, useState } from "react";
import { api, confirmDelete, errorText, type Tree, type TreeNode } from "../api";
import { filterDuplicates, findDuplicates, hasLastPassword, type DuplicateGroup, type DuplicateHost } from "../duplicates";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { protocolTag } from "../serial";
import Movable from "./Movable";
import { input } from "./settingsForm";

interface Props {
  /** With the team lists. */
  tree: Tree;
  onReveal: (id: string) => void;
  /** The personal tree without the host. */
  onDeleted: (after: { tree: Tree; deleted: string }, node: TreeNode) => void;
  onClose: () => void;
}

/** Groups drawn at once: with thousands the window would open slowly. */
const PAGE = 100;

/** Where the user was when a host was shown in the tree, to go on there. */
let left: { filter: string; count: number; scroll: number } | null = null;

/** Hosts stored more than once; the user decides which one goes. */
export default function DuplicateHosts({ tree, onReveal, onDeleted, onClose }: Props) {
  const [start] = useState(left);
  const [filter, setFilter] = useState(start?.filter ?? "");
  const [count, setCount] = useState(start?.count ?? PAGE);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const groups = useMemo(() => findDuplicates(tree), [tree]);
  const shown = useMemo(() => filterDuplicates(groups, filter), [groups, filter]);
  const entries = useMemo(() => groups.reduce((sum, group) => sum + group.hosts.length, 0), [groups]);

  useEffect(() => {
    if (start && list.current) list.current.scrollTop = start.scroll;
    left = null;
  }, [start]);
  useLayer(ESC.dialog, onClose);

  function show(id: string) {
    left = { filter, count, scroll: list.current?.scrollTop ?? 0 };
    onClose();
    onReveal(id);
  }

  async function remove(group: DuplicateGroup, { node, folder }: DuplicateHost) {
    setBusy(true);
    setError(null);
    try {
      const question = t("dup.confirm", { name: node.name, folder: folder || t("app.root_option") });
      if (await confirmDelete(hasLastPassword(group, node) ? `${question}\n\n${t("dup.confirm_password")}` : question)) onDeleted(await api.remove(node.id), node);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("dup.title")} className="flex max-h-[90vh] w-[56rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{t("dup.title")}</h2>
        <p className="text-xs text-slate-400">{t("dup.hint")}</p>
        {groups.length === 0 ? (
          <p role="status" className="py-6 text-center text-slate-400">{t("dup.none")}</p>
        ) : (
          <>
            <div className="flex items-center gap-4">
              <input
                autoFocus
                autoComplete="off"
                spellCheck={false}
                className={`${input} min-w-0 max-w-80 flex-1`}
                aria-label={t("dup.filter")}
                placeholder={t("dup.filter")}
                value={filter}
                onChange={(e) => {
                  setFilter(e.target.value);
                  setCount(PAGE);
                }}
              />
              <span role="status" className="text-xs text-slate-400">{t("dup.count", { n: groups.length, hosts: entries })}</span>
            </div>
            <div ref={list} data-dup-list className="min-h-40 flex-1 overflow-y-auto rounded-md border border-slate-800">
              {shown.length === 0 && <p className="px-3 py-4 text-xs text-slate-500">{t("dup.no_match")}</p>}
              {shown.length > 0 && (
                <table className="w-full table-fixed text-left text-xs">
                  <colgroup>
                    <col className="w-[30%]" />
                    <col />
                    <col className="w-36" />
                    <col className="w-28" />
                    <col className="w-28" />
                  </colgroup>
                  <thead className="sticky top-0 bg-slate-900 text-slate-400">
                    <tr>
                      <th className="py-1.5 pl-3 font-normal">{t("dup.name")}</th>
                      <th className="font-normal">{t("dup.folder")}</th>
                      <th className="font-normal">{t("dup.user")}</th>
                      <th className="font-normal">{t("dup.password")}</th>
                      <th />
                    </tr>
                  </thead>
                  {shown.slice(0, count).map((group) => (
                    <tbody key={group.key} data-dup-group={group.key}>
                      <tr className="border-t border-slate-800 bg-slate-800/40">
                        <th colSpan={5} scope="rowgroup" className="px-3 py-1.5 font-normal">
                          <span className="flex items-baseline gap-2">
                            <span className="shrink-0 text-[10px] text-slate-500">{protocolTag(group.protocol)}</span>
                            <span className="select-text truncate font-mono text-slate-200">{group.address}</span>
                            <span className="ml-auto shrink-0 text-slate-500">{t("dup.records", { n: group.hosts.length })}</span>
                          </span>
                        </th>
                      </tr>
                      {group.hosts.map((host) => {
                        const { node, folder } = host;
                        const place = folder || t("app.root_option");
                        return (
                          <tr key={node.id} data-dup-host={node.id} className="hover:bg-slate-800/40">
                            <td className="py-1 pl-3 pr-2">
                              <button type="button" className="block max-w-full truncate text-left text-sky-400 hover:underline" title={`${node.name}\n${t("dup.show")}`} onClick={() => show(node.id)}>
                                {node.name}
                              </button>
                            </td>
                            <td className="truncate pr-2 text-slate-300" title={place}>{place}</td>
                            <td className="truncate pr-2 text-slate-300" title={node.username ?? undefined}>{node.username}</td>
                            <td className={node.ownPassword ? "text-emerald-400" : "text-slate-500"}>{t(node.ownPassword ? "dup.yes" : "dup.no")}</td>
                            <td className="pr-3 text-right">
                              {node.team ? (
                                <span className="text-slate-500" title={t("dup.team_title")}>{t("dup.team")}</span>
                              ) : (
                                <button type="button" disabled={busy} className="rounded px-2 py-0.5 text-red-400 hover:bg-slate-800 disabled:opacity-50" aria-label={t("dup.delete_of", { name: node.name, folder: place })} onClick={() => void remove(group, host)}>
                                  {t("common.delete")}
                                </button>
                              )}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  ))}
                </table>
              )}
              {shown.length > count && (
                <button type="button" className="w-full border-t border-slate-800 py-2 text-xs text-sky-400 hover:bg-slate-800" onClick={() => setCount(count + PAGE)}>
                  {t("dup.more", { n: Math.min(PAGE, shown.length - count) })}
                </button>
              )}
            </div>
          </>
        )}
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end">
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
