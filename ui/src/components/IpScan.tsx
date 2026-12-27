import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { api, errorText, type ScanPlan, type Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { choicesOf, listedHosts, SCAN_PORTS, sortedRows, suggestedName, withNews, type ScanRow } from "../ipScan";
import { folderChoices } from "../selection";
import { serviceOf } from "../services";
import Movable from "./Movable";
import { input } from "./settingsForm";

export interface ScanStart {
  /** Subnet to start with; empty when nothing is chosen. */
  range: string;
  ports?: string;
}

interface Props {
  start: ScanStart;
  /** Own list, where the hosts go. */
  ownTree: Tree;
  /** With the team list: hosts in it are listed already. */
  tree: Tree;
  /** Folder chosen in the list. */
  folder: string | null;
  onAdded: (tree: Tree) => void;
  onClose: () => void;
}

const primary = "rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50";
const plain = "rounded-md px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50";
const cell = "w-full rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5";

function duration(seconds: number): string {
  return seconds < 90 ? t("scan.seconds", { n: seconds }) : t("scan.minutes", { n: Math.ceil(seconds / 60) });
}

/** Scans one subnet and adds the hosts the user picks to a folder. */
export default function IpScan({ start, ownTree, tree, folder: startFolder, onAdded, onClose }: Props) {
  const [range, setRange] = useState(start.range);
  const [ports, setPorts] = useState(start.ports || SCAN_PORTS);
  const [plan, setPlan] = useState<ScanPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  /** The subnet the rows belong to; null before the first scan. */
  const [scanned, setScanned] = useState<string | null>(null);
  const [rows, setRows] = useState<ReadonlyMap<string, ScanRow>>(new Map());
  /** While a scan runs. */
  const [percent, setPercent] = useState<number | null>(null);
  const [stopped, setStopped] = useState(false);
  const [silent, setSilent] = useState(false);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [names, setNames] = useState<Readonly<Record<string, string>>>({});
  const [kinds, setKinds] = useState<Readonly<Record<string, string>>>({});
  const [folder, setFolder] = useState(startFolder ?? "");
  const [newFolder, setNewFolder] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [added, setAdded] = useState<number | null>(null);
  const folders = useMemo(() => folderChoices(ownTree, new Set()), [ownTree]);
  const listed = useMemo(() => listedHosts(tree.nodes), [tree]);
  const running = useRef<AbortController | null>(null);
  useEffect(() => () => running.current?.abort(), []);

  function close() {
    if (busy) return;
    if (running.current) running.current.abort();
    else onClose();
  }
  useLayer(ESC.dialog, close);

  // The program says what the text means, so the window and the scan cannot disagree.
  useEffect(() => {
    let current = true;
    if (!range.trim()) {
      setPlan(null);
      setPlanError(null);
      return;
    }
    api.scanPlan(range, ports).then(
      (next) => {
        if (!current) return;
        setPlan(next);
        setPlanError(null);
      },
      (err) => {
        if (!current) return;
        setPlan(null);
        setPlanError(errorText(err));
      },
    );
    return () => {
      current = false;
    };
  }, [range, ports]);

  async function scan() {
    const stop = new AbortController();
    running.current = stop;
    setError(null);
    setAdded(null);
    setStopped(false);
    setRows(new Map());
    setPicked(new Set());
    setNames({});
    setKinds({});
    setPercent(0);
    setScanned(range.trim());
    setNewFolder(range.trim());
    try {
      const finished = await api.ipScan(
        range,
        ports,
        (news) => {
          // The last news can come after the end.
          if (running.current !== null && running.current !== stop) return;
          if (news.kind === "progress") setPercent((old) => (old === null ? null : news.percent));
          else setRows((old) => withNews(old, news));
        },
        stop.signal,
      );
      setStopped(!finished);
    } catch (err) {
      setError(errorText(err));
    } finally {
      running.current = null;
      setPercent(null);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (percent === null && plan && !busy) void scan();
  }

  const all = useMemo(() => sortedRows(rows).map((row) => ({ row, known: listed(row), choices: choicesOf(row) })), [rows, listed]);
  const quiet = all.filter(({ row }) => row.open.length === 0).length;
  const shown = silent ? all : all.filter(({ row }) => row.open.length > 0);
  // Only what can be seen is added.
  const chosen = shown.filter(({ row }) => picked.has(row.address));
  const fresh = shown.filter(({ known }) => !known);
  const toggle = (addresses: string[], on: boolean) => {
    const next = new Set(picked);
    for (const address of addresses) {
      if (on) next.add(address);
      else next.delete(address);
    }
    setPicked(next);
  };

  async function add() {
    setBusy(true);
    setError(null);
    try {
      const hosts = chosen.map(({ row, choices }) => {
        const { target, port } = choices.find((x) => x.key === kinds[row.address]) ?? choices[0]!;
        return { address: row.address, name: (names[row.address] ?? suggestedName(row)).trim(), target, port };
      });
      const result = await api.scanAdd(folder ? { folder } : { new: newFolder }, hosts);
      onAdded(result.tree);
      // More hosts go into the same folder.
      setFolder(result.folder);
      setPicked(new Set());
      setAdded(result.added);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("scan.title")} className={`flex max-h-[90vh] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm ${scanned === null ? "w-[36rem]" : "w-[56rem]"}`}>
        <h2 className="text-base font-semibold">{t("scan.title")}</h2>
        <form onSubmit={submit} className="space-y-2">
          <fieldset disabled={percent !== null} className="flex gap-2">
            <label className="block min-w-0 flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("scan.range")}</span>
              <input autoFocus autoComplete="off" spellCheck={false} data-scan="range" className={input} placeholder="192.168.1.x" value={range} onChange={(e) => setRange(e.target.value)} />
            </label>
            <label className="block min-w-0 flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("port.ports")}</span>
              <input autoComplete="off" spellCheck={false} data-scan="ports" className={input} placeholder={SCAN_PORTS} value={ports} onChange={(e) => setPorts(e.target.value)} />
            </label>
          </fieldset>
          <div className="flex min-h-8 items-center gap-3">
            <div className="min-w-0 flex-1 text-xs">
              {percent !== null ? (
                <div role="progressbar" aria-label={t("scan.running")} aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100} className="flex items-center gap-2 text-slate-400">
                  <span className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-slate-800">
                    <span className="block h-full bg-sky-500" style={{ width: `${percent}%` }} />
                  </span>
                  <span className="w-28 shrink-0 tabular-nums">{percent < 100 ? t("scan.percent", { n: percent }) : t("scan.names")}</span>
                </div>
              ) : planError ? (
                <p className="text-amber-400">{planError}</p>
              ) : plan ? (
                <p className="text-slate-400">
                  {plan.count === 1 ? t("scan.plan_one", { first: plan.first }) : t("scan.plan", { n: plan.count, first: plan.first, last: plan.last })} · {t("scan.longest", { time: duration(plan.seconds) })}
                </p>
              ) : (
                <p className="text-slate-500">{t("scan.hint")}</p>
              )}
            </div>
            {percent === null ? (
              <button type="submit" disabled={!plan || busy} className={primary}>
                {t(scanned === null ? "scan.run" : "scan.again")}
              </button>
            ) : (
              <button type="button" className="rounded-md border border-slate-600 px-3 py-1.5 hover:bg-slate-800" onClick={() => running.current?.abort()}>
                {t("scan.stop")}
              </button>
            )}
          </div>
          {plan?.public && percent === null && <p className="rounded-md border border-amber-800 bg-amber-900/30 px-3 py-2 text-xs text-amber-200">{t("scan.public")}</p>}
          {plan?.can_ping === false && <p className="rounded-md border border-amber-800 bg-amber-900/30 px-3 py-2 text-xs text-amber-200">{t("scan.cannot_ping")}</p>}
          <p className="text-xs text-slate-500">{t("scan.warning")}</p>
        </form>
        {scanned !== null && (
          <>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-400">
              <span role="status">
                {t("scan.found", { range: scanned, n: all.length })}
                {stopped && ` · ${t("scan.stopped")}`}
              </span>
              {quiet > 0 && (
                <label className="ml-auto flex items-center gap-2" title={t("scan.quiet_title")}>
                  <input type="checkbox" checked={silent} onChange={(e) => setSilent(e.target.checked)} />
                  {t("scan.quiet", { n: quiet })}
                </label>
              )}
            </div>
            <div className="min-h-40 flex-1 overflow-y-auto rounded-md border border-slate-800">
              {shown.length === 0 && <p className="px-3 py-4 text-xs text-slate-500">{t(percent !== null ? "scan.waiting" : quiet > 0 ? "scan.only_quiet" : "scan.none")}</p>}
              {shown.length > 0 && (
                <table className="w-full table-fixed text-left text-xs">
                  <colgroup>
                    <col className="w-9" />
                    <col className="w-32" />
                    <col />
                    <col className="w-52" />
                    <col className="w-36" />
                    <col className="w-40" />
                  </colgroup>
                  <thead className="sticky top-0 bg-slate-900 text-slate-400">
                    <tr className="border-b border-slate-800">
                      <th className="py-1.5 pl-3">
                        <input
                          type="checkbox"
                          aria-label={t("scan.all")}
                          title={t("scan.all")}
                          disabled={fresh.length === 0}
                          checked={fresh.length > 0 && fresh.every(({ row }) => picked.has(row.address))}
                          onChange={(e) => toggle(fresh.map(({ row }) => row.address), e.target.checked)}
                        />
                      </th>
                      <th className="font-normal">{t("scan.address")}</th>
                      <th className="font-normal">{t("scan.name")}</th>
                      <th className="font-normal">{t("scan.open")}</th>
                      <th className="font-normal">{t("scan.kind")}</th>
                      <th className="font-normal">{t("scan.listed")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shown.map(({ row, known, choices }) => (
                      <tr key={row.address} data-scan-row={row.address} className="border-b border-slate-800 last:border-0">
                        <td className="py-1.5 pl-3">
                          <input type="checkbox" aria-label={row.address} checked={picked.has(row.address)} onChange={(e) => toggle([row.address], e.target.checked)} />
                        </td>
                        <td className="select-text truncate font-mono">{row.address}</td>
                        <td className="py-1 pr-2">
                          <input className={cell} aria-label={t("scan.name_of", { address: row.address })} title={row.dns ?? undefined} spellCheck={false} value={names[row.address] ?? suggestedName(row)} onChange={(e) => setNames({ ...names, [row.address]: e.target.value })} />
                        </td>
                        <td className="py-1 pr-2">
                          <span className="flex flex-wrap gap-1">
                            {row.open.map(({ port }) => (
                              <span key={port} className="whitespace-nowrap rounded bg-slate-800 px-1.5 text-slate-300">
                                <span className="tabular-nums">{port}</span>
                                {serviceOf(port) && <span className="ml-1 text-slate-500">{serviceOf(port)}</span>}
                              </span>
                            ))}
                            {row.open.length === 0 && <span className="text-slate-500">{t("scan.no_port")}</span>}
                          </span>
                        </td>
                        <td className="py-1 pr-2">
                          <select className={cell} aria-label={t("scan.kind_of", { address: row.address })} value={choices.some((x) => x.key === kinds[row.address]) ? kinds[row.address] : choices[0]!.key} onChange={(e) => setKinds({ ...kinds, [row.address]: e.target.value })}>
                            {choices.map((x) => (
                              <option key={x.key} value={x.key}>
                                {x.label}
                              </option>
                            ))}
                          </select>
                        </td>
                        <td className="truncate pr-3 text-emerald-400" title={known?.name}>
                          {known && `\u2713 ${known.name}`}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
            <label className="flex items-center gap-2 text-xs">
              <span className="shrink-0 text-slate-400">{t("virtual.folder")}</span>
              <select className={`${cell} max-w-56 py-1`} value={folder} onChange={(e) => setFolder(e.target.value)}>
                <option value="">{t("virtual.new_folder")}</option>
                {folders.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
              {!folder && <input className={`${cell} max-w-44 py-1`} aria-label={t("virtual.new_folder")} value={newFolder} onChange={(e) => setNewFolder(e.target.value)} />}
            </label>
          </>
        )}
        {added !== null && <p role="status" className="text-xs text-emerald-400">{t("scan.added", { n: added })}</p>}
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" disabled={busy} className={plain} onClick={onClose}>
            {t("common.close")}
          </button>
          {scanned !== null && (
            <button type="button" disabled={busy || chosen.length === 0 || (!folder && !newFolder.trim())} className={primary} onClick={() => void add()}>
              {t(busy ? "import.busy" : "scan.add", { n: chosen.length })}
            </button>
          )}
        </div>
      </Movable>
    </div>
  );
}
