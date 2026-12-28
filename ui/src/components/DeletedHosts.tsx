import { useCallback, useEffect, useMemo, useState } from "react";
import { api, confirmDelete, errorText, type DeletedNode, type Restored } from "../api";
import { daysLeft, filterDeleted, withFolders } from "../deleted";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t } from "../i18n";
import Movable from "./Movable";
import { input } from "./settingsForm";

interface Props {
  onRestored: (back: Restored, entry: DeletedNode) => void;
  /** These entries are gone, whichever way. */
  onGone: (ids: string[]) => void;
  onClose: () => void;
}

/** Rows drawn at once. */
const PAGE = 100;
/** Hosts of a folder named in its tooltip. */
const NAMED = 15;

const button = "rounded px-2 py-0.5 hover:bg-slate-800 disabled:opacity-50";
const when = (at: number) => new Date(at).toLocaleString(getLang(), { dateStyle: "short", timeStyle: "short" });

/** Deleted hosts and folders, to restore them. */
export default function DeletedHosts({ onRestored, onGone, onClose }: Props) {
  const [list, setList] = useState<DeletedNode[] | null>(null);
  const [filter, setFilter] = useState("");
  const [count, setCount] = useState(PAGE);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** Entry whose folder is deleted too: with it or alone? */
  const [asked, setAsked] = useState<string | null>(null);
  const [now] = useState(Date.now);
  const shown = useMemo(() => filterDeleted(list ?? [], filter), [list, filter]);

  const load = useCallback(async () => setList(await api.deletedList()), []);
  useEffect(() => {
    load().catch((err) => setError(errorText(err)));
  }, [load]);
  useLayer(ESC.dialog, onClose);

  async function act(work: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (err) {
      setError(errorText(err));
    } finally {
      // Also after half of it: the rows show what is still there.
      await load().catch(() => undefined);
      setBusy(false);
    }
  }

  const restore = (entries: DeletedNode[]) =>
    act(async () => {
      setAsked(null);
      for (const entry of entries) {
        const back = await api.deletedRestore(entry.id);
        onGone([entry.id]);
        onRestored(back, entry);
      }
    });

  const forget = (entries: DeletedNode[], question: string) =>
    act(async () => {
      if (!(await confirmDelete(question))) return;
      const ids = entries.map((entry) => entry.id);
      await api.deletedForget(ids);
      onGone(ids);
    });

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("deleted.title")} className="flex max-h-[90vh] w-[56rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{t("deleted.title")}</h2>
        <p className="text-xs text-slate-400">{t("deleted.hint")}</p>
        {list?.length === 0 && (
          <p role="status" className="py-6 text-center text-slate-400">{t("deleted.none")}</p>
        )}
        {!!list?.length && (
          <>
            <input
              autoFocus
              autoComplete="off"
              spellCheck={false}
              className={`${input} max-w-80`}
              aria-label={t("dup.filter")}
              placeholder={t("dup.filter")}
              value={filter}
              onChange={(e) => {
                setFilter(e.target.value);
                setCount(PAGE);
              }}
            />
            <div className="min-h-40 flex-1 overflow-y-auto rounded-md border border-slate-800">
              {shown.length === 0 && <p className="px-3 py-4 text-xs text-slate-500">{t("dup.no_match")}</p>}
              {shown.length > 0 && (
                <table className="w-full table-fixed text-left text-xs">
                  <colgroup>
                    <col className="w-[24%]" />
                    <col className="w-[16%]" />
                    <col />
                    <col className="w-36" />
                    <col className="w-60" />
                  </colgroup>
                  <thead className="sticky top-0 bg-slate-900 text-slate-400">
                    <tr>
                      <th className="py-1.5 pl-3 font-normal">{t("dup.name")}</th>
                      <th className="font-normal">{t("deleted.address")}</th>
                      <th className="font-normal">{t("dup.folder")}</th>
                      <th className="font-normal">{t("deleted.at")}</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {shown.slice(0, count).map((entry) => {
                      const place = entry.folders.join(" / ") || t("app.root_option");
                      const inside = entry.hosts.slice(0, NAMED).map(([name]) => name);
                      if (entry.hosts.length > NAMED) inside.push("…");
                      return (
                        <tr key={entry.id} data-deleted={entry.name} className="border-t border-slate-800 hover:bg-slate-800/40">
                          <td className="truncate py-1.5 pl-3 pr-2 text-slate-200" title={entry.name}>
                            {entry.isFolder && "\u{1f4c1} "}
                            {entry.name}
                          </td>
                          <td className="truncate pr-2 text-slate-300" title={inside.join("\n") || entry.host}>
                            {entry.isFolder ? t("deleted.hosts", { n: entry.hosts.length }) : entry.host}
                          </td>
                          <td className="pr-2 text-slate-300" title={place}>
                            <span className="block truncate">{place}</span>
                            {!entry.hasPlace && <span className="block truncate text-amber-400">{t("deleted.folder_gone")}</span>}
                          </td>
                          <td className="pr-2 text-slate-300">
                            {when(entry.deletedAt)}
                            <span className="block text-slate-500">{t("deleted.days", { n: daysLeft(entry, now) })}</span>
                          </td>
                          <td className="pr-3 text-right">
                            {asked === entry.id ? (
                              <>
                                <button type="button" autoFocus disabled={busy} className={`${button} text-sky-400`} onClick={() => void restore(withFolders(list, entry))}>
                                  {t("deleted.with_folder")}
                                </button>
                                <button type="button" disabled={busy} className={`${button} text-sky-400`} title={t("deleted.alone_title")} onClick={() => void restore([entry])}>
                                  {t("deleted.alone")}
                                </button>
                              </>
                            ) : (
                              <>
                                <button type="button" disabled={busy} className={`${button} text-sky-400`} aria-label={t("deleted.restore_of", { name: entry.name })} onClick={() => (entry.folderEntry ? setAsked(entry.id) : void restore([entry]))}>
                                  {t("team.restore")}
                                </button>
                                <button
                                  type="button"
                                  disabled={busy}
                                  className={`${button} text-red-400`}
                                  aria-label={t("deleted.forget_of", { name: entry.name })}
                                  onClick={() => void forget([entry], t("deleted.forget_confirm", { name: entry.name }))}
                                >
                                  {t("deleted.forget")}
                                </button>
                              </>
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              )}
              {shown.length > count && (
                <button type="button" className="w-full border-t border-slate-800 py-2 text-xs text-sky-400 hover:bg-slate-800" onClick={() => setCount(count + PAGE)}>
                  {t("deleted.more", { n: Math.min(PAGE, shown.length - count) })}
                </button>
              )}
            </div>
          </>
        )}
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          {!!list?.length && (
            <button type="button" disabled={busy} className="mr-auto rounded-md px-3 py-1.5 text-red-400 hover:bg-slate-800 disabled:opacity-50" onClick={() => void forget(list, t("deleted.forget_all_confirm", { n: list.length }))}>
              {t("deleted.forget_all")}
            </button>
          )}
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
  );
}
