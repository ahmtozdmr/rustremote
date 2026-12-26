import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, type DeviceColumns, type DeviceFile, type DeviceImportItem, type DeviceImportPreview, type DeviceImported, type DeviceList, type LoginProtocol } from "../api";
import { deviceName, LOGIN_PROTOCOLS, mapComplete, PREVIEW_TABS, previewCount, previewItems, protocolChoice, withProtocolChoice, type PreviewTab } from "../devices";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import Movable from "./Movable";
import { input } from "./settingsForm";

interface Props {
  onClose: () => void;
  onImported: (list: DeviceList) => void;
}

const MAX_ROWS = 200;

const TAB_LABEL: Record<PreviewTab, string> = {
  new: "devices.tab.new",
  changed: "devices.tab.changed",
  conflict: "devices.tab.conflict",
  repeated: "devices.tab.repeated",
  no_host: "devices.tab.no_host",
  check: "devices.tab.check",
  same: "devices.tab.same",
  missing: "devices.tab.missing",
  skipped: "devices.tab.skipped",
};

/** Lists that need a look before the import. */
const WARN: PreviewTab[] = ["conflict", "repeated", "check", "skipped"];

const SKIP_LABEL: Record<DeviceImportPreview["skipped"][number]["reason"], string> = {
  no_address: "devices.skip.no_address",
  bad_address: "devices.skip.bad_address",
  no_password: "devices.skip.no_password",
  unknown_protocol: "devices.skip.unknown_protocol",
  unusable: "devices.skip.unusable",
};

/** Import of an Excel or CSV file into the device password list. Passwords stay in Rust: neither the columns nor the preview show them. */
export default function DeviceImport({ onClose, onImported }: Props) {
  const [path, setPath] = useState("");
  const [file, setFile] = useState<DeviceFile | null>(null);
  const [map, setMap] = useState<DeviceColumns | null>(null);
  const [protocols, setProtocols] = useState<Record<number, LoginProtocol>>({});
  const [preview, setPreview] = useState<DeviceImportPreview | null>(null);
  const [tab, setTab] = useState<PreviewTab>("new");
  const [removeMissing, setRemoveMissing] = useState(false);
  const [done, setDone] = useState<DeviceImported | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // A running import is not interrupted.
  useLayer(ESC.dialog, () => void (busy || onClose()));

  async function read(next: string, sheet: string | null) {
    setError(null);
    setFile(null);
    setPreview(null);
    setProtocols({});
    setRemoveMissing(false);
    if (!next.trim()) return;
    try {
      const info = await api.deviceImportRead(next, sheet);
      setFile(info);
      setMap(info.suggested);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function pick() {
    const picked = await open({ multiple: false, directory: false, filters: [{ name: "Excel, CSV", extensions: ["xlsx", "xlsm", "xls", "csv", "txt"] }] });
    if (typeof picked !== "string") return;
    setPath(picked);
    await read(picked, null);
  }

  const request = file && map && mapComplete(map) ? { path, sheet: file.sheet, map, protocols, stamp: file.stamp } : null;
  // The newest answer wins when the columns are changed quickly.
  const asked = useRef(0);
  useEffect(() => {
    const id = ++asked.current;
    if (!request) {
      setPreview(null);
      return;
    }
    setError(null);
    api
      .deviceImportPreview(request)
      .then((next) => {
        if (id !== asked.current) return;
        setPreview(next);
        // Stay on a list that is not empty.
        setTab((now) => (previewCount(next, now) ? now : (PREVIEW_TABS.find((x) => previewCount(next, x)) ?? "new")));
      })
      .catch((err) => {
        if (id !== asked.current) return;
        setPreview(null);
        setError(errorText(err));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file, map, protocols]);

  async function run() {
    if (!request) return;
    setBusy(true);
    setError(null);
    try {
      const result = await api.deviceImportApply(request, removeMissing);
      setDone(result);
      onImported(result.list);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  function setProtocol(item: DeviceImportItem, value: string) {
    const next = { ...protocols };
    const chosen = LOGIN_PROTOCOLS.find((p) => p === value);
    if (chosen) next[item.line] = chosen;
    else delete next[item.line];
    setProtocols(next);
  }

  const label = (c: DeviceFile["columns"][number]) => (c.title ? `${c.letter}: ${c.title}` : t("devices.column", { letter: c.letter, n: c.filled }));
  const columns = (field: "ip" | "host" | "username" | "password") =>
    file &&
    map && (
      <label className="block min-w-0 flex-1 space-y-1">
        <span className="text-xs text-slate-400">{t(`devices.${field}`)}</span>
        <select className={input} value={map[field] ?? ""} onChange={(e) => setMap({ ...map, [field]: e.target.value === "" ? null : Number(e.target.value) })}>
          <option value="">{t("devices.no_column")}</option>
          {file.columns.map((c) => (
            <option key={c.index} value={c.index}>
              {label(c)}
            </option>
          ))}
        </select>
      </label>
    );

  const changes = preview ? previewCount(preview, "new") + previewCount(preview, "changed") : 0;
  const removals = preview && removeMissing ? preview.missing.length : 0;
  const items = preview ? previewItems(preview, tab) : [];

  if (done) {
    return (
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
        <Movable className="w-[34rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
          <h2 className="text-base font-semibold">{t("devices.import_title")}</h2>
          <p className="text-emerald-400">{t("devices.done", { added: done.added, changed: done.changed, removed: done.removed })}</p>
          <div className="space-y-1 rounded-md border border-amber-700 bg-amber-950/30 p-3 text-xs text-amber-300">
            <p>{t("devices.after_file")}</p>
            <p>{t("devices.after_backup")}</p>
          </div>
          <div className="flex justify-end">
            <button type="button" autoFocus className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600" onClick={onClose}>
              {t("common.ok")}
            </button>
          </div>
        </Movable>
      </div>
    );
  }

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable className="flex max-h-[90vh] w-[54rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{t("devices.import_title")}</h2>
        <p className="text-xs text-slate-500">{t("devices.import_info")}</p>
        <div className="flex gap-2">
          <input
            className={input}
            value={path}
            placeholder={t("devices.file_example")}
            aria-label={t("devices.file")}
            onChange={(e) => {
              setPath(e.target.value);
              setFile(null);
            }}
            onBlur={() => !file && void read(path, null)}
          />
          <button type="button" className="shrink-0 rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800" onClick={() => void pick()}>
            {t("common.browse")}
          </button>
          {file && file.sheets.length > 1 && (
            <select className={`${input} max-w-48`} value={file.sheet ?? ""} aria-label={t("devices.sheet")} onChange={(e) => void read(path, e.target.value)}>
              {file.sheets.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          )}
        </div>

        {file && map && (
          <div className="flex gap-2">
            {columns("ip")}
            {columns("host")}
            <label className="block min-w-0 flex-1 space-y-1">
              <span className="text-xs text-slate-400">{t("devices.protocol")}</span>
              <select className={input} value={protocolChoice(map)} onChange={(e) => setMap(withProtocolChoice(map, e.target.value))}>
                <option value="">{t("devices.all_every")}</option>
                {LOGIN_PROTOCOLS.map((p) => (
                  <option key={p} value={p}>
                    {t("devices.all_one", { protocol: p.toUpperCase() })}
                  </option>
                ))}
                {file.columns.map((c) => (
                  <option key={c.index} value={`c${c.index}`}>
                    {label(c)}
                  </option>
                ))}
              </select>
            </label>
            {columns("username")}
            {columns("password")}
          </div>
        )}
        {file && map && !mapComplete(map) && <p className="text-xs text-amber-400">{t("devices.map_needed")}</p>}

        {preview && (
          <>
            <p className="text-xs text-slate-400">{t("devices.covered", { n: preview.covered, total: preview.connections })}</p>
            <div className="flex flex-wrap gap-1">
              {PREVIEW_TABS.filter((x) => previewCount(preview, x) > 0).map((x) => (
                <button
                  key={x}
                  type="button"
                  className={`rounded-md px-2 py-1 text-xs ${tab === x ? "bg-sky-800 text-white" : `${WARN.includes(x) ? "text-amber-400" : "text-slate-400"} hover:bg-slate-800`}`}
                  onClick={() => setTab(x)}
                >
                  {t(TAB_LABEL[x])} {previewCount(preview, x)}
                </button>
              ))}
            </div>
            <p className="text-xs text-slate-500">{t(`devices.tabinfo.${tab}`)}</p>
            <div className="min-h-32 flex-1 overflow-y-auto rounded-md border border-slate-800">
              {tab === "skipped" ? (
                <ul className="divide-y divide-slate-800 text-xs">
                  {preview.skipped.slice(0, MAX_ROWS).map((s) => (
                    <li key={s.line} className="flex gap-3 px-3 py-1.5">
                      <span className="w-20 text-slate-500">{t("devices.row", { n: s.line })}</span>
                      {t(SKIP_LABEL[s.reason])}
                    </li>
                  ))}
                </ul>
              ) : (
                <table className="w-full table-fixed text-left text-xs">
                  <tbody>
                    {(tab === "missing" ? preview.missing.map((e) => ({ ...e, line: 0, key: e.id })) : items.map((i, n) => ({ ...i, key: `${i.line}-${n}` })))
                      .slice(0, MAX_ROWS)
                      .map((row) => (
                        <tr key={row.key} className="border-b border-slate-800 last:border-0">
                          <td className="w-20 px-3 py-1.5 text-slate-500">{row.line ? t("devices.row", { n: row.line }) : ""}</td>
                          <td className="truncate py-1.5 pr-2" title={deviceName(row)}>
                            {deviceName(row)}
                          </td>
                          <td className="w-1/4 truncate py-1.5 pr-2" title={row.username}>
                            {row.username || <span className="text-slate-500">{t("devices.no_user")}</span>}
                          </td>
                          <td className="w-36 py-1 pr-2">
                            {"status" in row && (row.repeated || protocols[row.line] || (row.status === "conflict" && !row.protocol)) ? (
                              <select
                                className="w-full rounded border border-slate-700 bg-slate-950 px-1 py-0.5"
                                aria-label={t("devices.protocol")}
                                value={protocols[row.line] ?? ""}
                                onChange={(e) => setProtocol(row, e.target.value)}
                              >
                                <option value="">{t("devices.every")}</option>
                                {LOGIN_PROTOCOLS.map((p) => (
                                  <option key={p} value={p}>
                                    {p.toUpperCase()}
                                  </option>
                                ))}
                              </select>
                            ) : (
                              <span className="text-slate-400">{row.protocol?.toUpperCase() ?? t("devices.every")}</span>
                            )}
                          </td>
                          <td className="w-44 truncate py-1.5 pr-3 text-right text-slate-500">
                            {"status" in row &&
                              (tab === "check"
                                ? t(row.number ? "devices.is_number" : "devices.has_spaces")
                                : row.hosts
                                  ? t("devices.n_hosts", { n: row.hosts })
                                  : t("devices.no_host"))}
                          </td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              )}
            </div>
            {previewCount(preview, tab) > MAX_ROWS && <p className="text-xs text-slate-500">{t("devices.first_rows", { n: MAX_ROWS, total: previewCount(preview, tab) })}</p>}
            {preview.missing.length > 0 && (
              <label className="flex items-center gap-2 text-xs">
                <input type="checkbox" checked={removeMissing} onChange={(e) => setRemoveMissing(e.target.checked)} />
                {t("devices.remove_missing", { n: preview.missing.length })}
              </label>
            )}
          </>
        )}

        {error && <p className="text-xs text-red-400">{error}</p>}
        <div className="flex items-center justify-end gap-2">
          <button type="button" disabled={busy} className="rounded-md px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50" onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button
            type="button"
            disabled={busy || !preview || changes + removals === 0}
            className="rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50"
            onClick={() => void run()}
          >
            {t(busy ? "import.busy" : "devices.import_button", { n: changes + removals })}
          </button>
        </div>
      </Movable>
    </div>
  );
}
