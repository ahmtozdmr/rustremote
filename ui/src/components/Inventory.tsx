import { useCallback, useEffect, useMemo, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type ConfigKind, type DeviceAnswer, type InventoryDevice, type Tree } from "../api";
import { canRun, toCsv } from "../bulkRun";
import { CONFIG_KINDS, kindTitle } from "../configBackup";
import { filterInventory, INVENTORY_COMMANDS, sortInventory, type InventoryColumn } from "../deviceRead";
import { startReadRun, useReadRun } from "../deviceReadStore";
import { getLang, t, useLang } from "../i18n";
import { hostsOf } from "../selection";
import { Frame, plain, primary, quiet } from "./BulkCommand";
import DevicePlan from "./DevicePlan";
import { RawOutput, small, when } from "./deviceParts";
import { input } from "./nodeFields";
import ReadProgress from "./ReadProgress";

type View = { name: "list" } | { name: "plan"; ids: string[] } | { name: "results" };

const PARALLEL = 5;
const COLUMNS: InventoryColumn[] = ["name", "host", "kind", "model", "serial", "version", "uptime", "takenAt"];

const uptimeText = (secs: number) => (secs >= 86_400 ? t("inv.days", { n: Math.floor(secs / 86_400) }) : t("inv.hours", { n: Math.floor(secs / 3_600) }));

/** Model, serial number, version and uptime of switches and firewalls, as they were read. */
export default function Inventory({ ids, results, tree, onClose }: { ids: string[]; results?: boolean; tree: Tree; onClose: () => void }) {
  useLang();
  const run = useReadRun();
  const [devices, setDevices] = useState<InventoryDevice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View | null>(results || run?.running ? { name: "results" } : null);
  const running = !!run?.running;
  const load = useCallback(
    () =>
      api
        .inventoryList()
        .then(setDevices)
        .catch((err) => {
          setError(errorText(err));
          setDevices([]);
        }),
    [],
  );
  // Also when a run ends: it has stored something.
  useEffect(() => void load(), [load, running]);
  // Today's names, not those from when it was read.
  const named = useMemo(() => {
    const nodes = new Map(tree.nodes.map((n) => [n.id, n]));
    return devices?.map((d) => ({ ...d, name: nodes.get(d.nodeId)?.name ?? d.name, host: nodes.get(d.nodeId)?.host || d.host })) ?? null;
  }, [devices, tree]);
  const scope = useMemo(() => (ids.length > 0 ? hostsOf(tree, ids).filter(canRun).map((h) => h.id) : null), [ids, tree]);
  const shown = view ?? (named ? (named.some((d) => !scope || scope.includes(d.nodeId)) ? ({ name: "list" } as const) : ({ name: "plan", ids } as const)) : null);

  if (shown?.name === "results" && run) return <ReadProgress run={run} onClose={onClose} onShow={() => setView({ name: "list" })} onAgain={(failed) => setView({ name: "plan", ids: failed })} />;
  if (!shown || !named || shown.name === "results")
    return (
      <Frame title={t("inv.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        <p className="flex-1 text-slate-500">{t("config.loading")}</p>
      </Frame>
    );
  if (shown.name === "plan")
    return (
      <DevicePlan
        key={shown.ids.join()}
        title={t("inv.plan_title")}
        ids={shown.ids}
        tree={tree}
        commands={INVENTORY_COMMANDS}
        note={t("inv.read_only")}
        go={(n) => t("inv.go", { n })}
        onBack={named.length > 0 ? () => setView({ name: "list" }) : undefined}
        onClose={onClose}
        onGo={(list, names) => {
          void startReadRun({ type: "inventory" }, list, names, PARALLEL);
          setView({ name: "results" });
        }}
      />
    );
  return <List devices={named} scope={scope} error={error} onClose={onClose} onChanged={load} onPlan={(list) => setView({ name: "plan", ids: list })} />;
}

function List({ devices, scope, error, onClose, onChanged, onPlan }: { devices: InventoryDevice[]; scope: string[] | null; error: string | null; onClose: () => void; onChanged: () => Promise<void>; onPlan: (ids: string[]) => void }) {
  const [text, setText] = useState("");
  const [kind, setKind] = useState<ConfigKind | "">("");
  const [before, setBefore] = useState("");
  const [everything, setEverything] = useState(false);
  const [sort, setSort] = useState<{ by: InventoryColumn; down: boolean }>({ by: "name", down: false });
  const [raw, setRaw] = useState<InventoryDevice | null>(null);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const inScope = useMemo(() => (scope && !everything ? devices.filter((d) => scope.includes(d.nodeId)) : devices), [devices, scope, everything]);
  const shown = useMemo(() => sortInventory(filterInventory(inScope, { text, kind, before }), sort.by, sort.down), [inScope, text, kind, before, sort]);
  const kinds = CONFIG_KINDS.filter((k) => devices.some((d) => d.kind === k));
  const unread = scope && !everything ? scope.filter((id) => !devices.some((d) => d.nodeId === id)) : [];

  async function saveCsv() {
    setNote(null);
    try {
      const path = await save({ defaultPath: t("inv.file_name"), filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!path) return;
      const heads = ["name", "host", "kind", "hostname", "unit", "model", "serial", "version", "patch", "uptime_days", "takenAt"].map((c) => t(`inv.col_${c}`));
      const rows = shown.flatMap((d) => {
        const units = d.units.length > 0 ? d.units : [{ name: null, model: null, serial: null }];
        // One line per box: spare part lists and contracts count boxes.
        return units.map((u) => [d.name, d.host, kindTitle(d.kind), d.hostname ?? "", u.name ?? "", u.model ?? "", u.serial ?? "", d.version ?? "", d.patch ?? "", d.uptime === null ? "" : String(Math.floor(d.uptime / 86_400)), when(d.takenAt)]);
      });
      await api.bulkRunSave(path, toCsv([heads, ...rows]));
      setNote({ ok: true, text: t("run.saved", { path }) });
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  if (raw) return <Output device={raw} onBack={() => setRaw(null)} onClose={onClose} onRemoved={() => { setRaw(null); void onChanged(); }} />;
  const missing = <span className="text-amber-400">{t("inv.unread")}</span>;
  const message = error ? { ok: false, text: error } : note;
  return (
    <Frame
      title={t("inv.title")}
      onClose={onClose}
      footer={
        <>
          <p role="status" className={`mr-auto text-xs ${message && !message.ok ? "select-text text-red-400" : "text-slate-500"}`}>{message?.text ?? t("inv.count", { n: shown.length, all: inScope.length })}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" className={plain} disabled={shown.length === 0} onClick={() => void saveCsv()}>{t("run.save")}</button>
          <button type="button" className={plain} onClick={() => onPlan(unread)}>{unread.length > 0 ? t("inv.read_new", { n: unread.length }) : t("config.other_devices")}</button>
          <button type="button" className={primary} disabled={shown.length === 0} onClick={() => onPlan(shown.map((d) => d.nodeId))}>{t("inv.read_again", { n: shown.length })}</button>
        </>
      }
    >
      <div className="flex shrink-0 flex-wrap items-center gap-2 text-xs">
        <input className={`${input} text-xs`} style={{ width: "16rem", paddingBlock: "0.25rem" }} type="search" placeholder={t("inv.search")} aria-label={t("inv.search")} value={text} onChange={(e) => setText(e.target.value)} />
        <select className={`${input} text-xs`} style={{ width: "auto", paddingBlock: "0.25rem" }} aria-label={t("inv.col_kind")} value={kind} onChange={(e) => setKind(e.target.value as ConfigKind | "")}>
          <option value="">{t("inv.all_kinds")}</option>
          {kinds.map((k) => (
            <option key={k} value={k}>
              {kindTitle(k)}
            </option>
          ))}
        </select>
        {kind ? (
          <label className="flex items-center gap-2 text-slate-400" title={t("inv.before_hint")}>
            {t("inv.before")}
            <input className={`${input} font-mono text-xs`} style={{ width: "11rem", paddingBlock: "0.25rem" }} placeholder={devices.find((d) => d.kind === kind && d.version)?.version ?? ""} value={before} onChange={(e) => setBefore(e.target.value)} data-inventory-before />
          </label>
        ) : (
          <span className="text-slate-500">{t("inv.choose_kind")}</span>
        )}
        {scope && (
          <label className="ml-auto flex items-center gap-1.5 text-slate-400">
            <input type="checkbox" checked={everything} onChange={(e) => setEverything(e.target.checked)} />
            {t("inv.everything")}
          </label>
        )}
      </div>
      <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-slate-800 text-xs">
        <table className="w-full" data-inventory>
          <thead className="sticky top-0 bg-slate-900 text-left text-slate-400">
            <tr>
              {COLUMNS.map((column) => (
                <th key={column} className="whitespace-nowrap px-2 py-1.5 font-medium" aria-sort={sort.by === column ? (sort.down ? "descending" : "ascending") : undefined}>
                  <button type="button" className="hover:text-slate-200" onClick={() => setSort({ by: column, down: sort.by === column && !sort.down })}>
                    {t(`inv.col_${column}`)} {sort.by === column && (sort.down ? "↓" : "↑")}
                  </button>
                </th>
              ))}
              <th />
            </tr>
          </thead>
          <tbody>
            {shown.map((d) => (
              <tr key={d.nodeId} className="border-t border-slate-800/60 align-top hover:bg-slate-800/40">
                <td className="px-2 py-1.5" title={d.hostname && d.hostname !== d.name ? t("inv.calls_itself", { name: d.hostname }) : undefined}>{d.name}</td>
                <td className="select-text px-2 py-1.5 font-mono text-slate-400">{d.host}</td>
                <td className="px-2 py-1.5 text-slate-400">{kindTitle(d.kind)}</td>
                <td className="select-text whitespace-nowrap px-2 py-1.5">{d.units.length > 0 ? d.units.map((u, n) => <span key={n} className="block">{u.name && <span className="text-slate-500">{u.name}: </span>}{u.model ?? missing}</span>) : missing}</td>
                <td className="select-text px-2 py-1.5 font-mono">{d.units.length > 0 ? d.units.map((u, n) => <span key={n} className="block">{u.serial ?? missing}</span>) : missing}</td>
                <td className="select-text px-2 py-1.5 font-mono">
                  {d.version ?? missing}
                  {d.patch && <span className="block text-slate-500">{d.patch}</span>}
                </td>
                <td className="whitespace-nowrap px-2 py-1.5" title={d.uptime !== null ? t("inv.started", { when: when(d.takenAt - d.uptime) }) : undefined}>{d.uptime !== null ? uptimeText(d.uptime) : missing}</td>
                <td className="whitespace-nowrap px-2 py-1.5 text-slate-500" title={when(d.takenAt)}>{new Date(d.takenAt * 1000).toLocaleDateString(getLang(), { dateStyle: "medium" })}</td>
                <td className="px-2 py-1.5 text-right">
                  <button type="button" className={small} title={t("read.output")} aria-label={`${d.name}: ${t("read.output")}`} onClick={() => setRaw(d)}>{t("inv.show")}</button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {shown.length === 0 && <p className="p-3 text-slate-500">{t("run.no_match")}</p>}
      </div>
    </Frame>
  );
}

function Output({ device, onBack, onClose, onRemoved }: { device: InventoryDevice; onBack: () => void; onClose: () => void; onRemoved: () => void }) {
  const [answers, setAnswers] = useState<DeviceAnswer[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.inventoryOutput(device.nodeId).then(setAnswers).catch((err) => setError(errorText(err)));
  }, [device.nodeId]);
  async function remove() {
    if (!(await confirmDelete(t("inv.delete_confirm", { name: device.name })))) return;
    try {
      await api.inventoryDelete([device.nodeId]);
      onRemoved();
    } catch (err) {
      setError(errorText(err));
    }
  }
  return (
    <Frame
      title={t("read.output_of", { name: device.name, when: when(device.takenAt) })}
      onClose={onClose}
      footer={
        <>
          <button type="button" className={`${quiet} mr-auto text-red-400`} onClick={() => void remove()}>{t("inv.delete")}</button>
          <button type="button" className={primary} onClick={onBack}>{t("common.back")}</button>
        </>
      }
    >
      {error && <p className="select-text text-red-400">{error}</p>}
      {answers ? <RawOutput answers={answers} /> : !error && <p className="flex-1 text-slate-500">{t("config.loading")}</p>}
    </Frame>
  );
}
