import { useState, type ReactNode } from "react";
import { api, errorText, type ConfigFound, type ConfigHit } from "../api";
import { kindTitle, type DeviceHistory } from "../configBackup";
import { t } from "../i18n";
import { Frame, plain, primary } from "./BulkCommand";
import CopyButton from "./CopyButton";
import { AsOf, Chip } from "./deviceParts";
import { input } from "./nodeFields";

export interface SearchState {
  /** In the field. */
  text: string;
  /** What `found` belongs to. */
  asked: string;
  found: ConfigFound[] | null;
}

type Group = "found" | "wide" | "none";
const GROUPS: Group[] = ["found", "wide", "none"];
const groupOf = (found: ConfigFound): Group => (found.total === 0 ? "none" : found.wide ? "wide" : "found");
/** Lines shown per device before "more". */
const FEW = 4;

/** Look into the newest stored configuration of every device. */
export default function ConfigSearch({ tabs, devices, state, onState, onLine, onClose }: {
  tabs: ReactNode;
  devices: DeviceHistory[];
  state: SearchState;
  onState: (next: SearchState) => void;
  onLine: (node: string, version: string, line: number) => void;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [group, setGroup] = useState<Group>("found");
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const { text, asked, found } = state;

  async function go(wanted: string) {
    if (!wanted.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      const list = await api.configSearch(wanted);
      onState({ text: wanted, asked: wanted.trim(), found: list });
      setOpen(new Set());
      setGroup(GROUPS.find((g) => list.some((f) => groupOf(f) === g)) ?? "found");
    } catch (err) {
      setError(errorText(err));
    }
    setBusy(false);
  }

  const byId = new Map(devices.map((d) => [d.nodeId, d]));
  const rows = (found ?? [])
    .flatMap((f) => {
      const device = byId.get(f.nodeId);
      const version = device?.versions.find((v) => v.id === f.version);
      return device && version ? [{ ...f, device, asOf: version.checkedAt }] : [];
    })
    .sort((a, b) => a.device.name.localeCompare(b.device.name, undefined, { numeric: true }));
  const shown = rows.filter((r) => groupOf(r) === group);
  const names = shown.map((r) => `${r.device.name}\t${r.device.host}`).join("\n");
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("lookup.note")}</p>
          <button type="button" className={plain} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      {tabs}
      <form
        className="flex shrink-0 gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void go(text);
        }}
      >
        <input className={`${input} py-1.5`} type="search" autoFocus placeholder={t("lookup.placeholder")} aria-label={t("config.tab_search")} value={text} onChange={(e) => onState({ ...state, text: e.target.value })} data-config-search />
        <button type="submit" className={primary} disabled={busy || !text.trim()}>{t(busy ? "lookup.busy" : "lookup.go")}</button>
      </form>
      {!found && (
        <div className="flex flex-1 flex-col gap-2 text-xs leading-relaxed text-slate-400">
          <p>{t("lookup.hint")}</p>
          <p className="flex flex-wrap gap-1.5">
            {["vlan 120", "10.20.30.40", "snmp-server"].map((example) => (
              <button key={example} type="button" className="rounded border border-slate-700 px-2 py-0.5 font-mono hover:bg-slate-800" onClick={() => void go(example)}>
                {example}
              </button>
            ))}
          </p>
        </div>
      )}
      {found && (
        <>
          <div className="flex shrink-0 flex-wrap items-center gap-1.5 text-xs">
            <span className="mr-1 text-slate-300">{t("lookup.result", { text: asked, n: rows.filter((r) => groupOf(r) === "found").length, all: rows.length })}</span>
            {GROUPS.filter((g) => g !== "wide" || rows.some((r) => groupOf(r) === "wide")).map((g) => (
              <Chip key={g} on={group === g} label={t(`lookup.group_${g}`)} n={rows.filter((r) => groupOf(r) === g).length} onClick={() => setGroup(g)} />
            ))}
            {shown.length > 0 && <CopyButton text={names} />}
          </div>
          {group === "wide" && <p className="shrink-0 text-xs text-slate-400">{t("lookup.wide_hint")}</p>}
          <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-found>
            {shown.map((r) => {
              const all = open.has(r.nodeId);
              const more = r.hits.length - FEW;
              return (
                <li key={r.nodeId} className="border-b border-slate-800/60 px-3 py-2 [content-visibility:auto]">
                  <div className="flex items-center gap-2">
                    <span className="truncate font-medium text-slate-200">{r.device.name}</span>
                    <span className="truncate font-mono text-slate-500">{r.device.host}</span>
                    <span className="shrink-0 text-slate-500">{kindTitle(r.device.kind)}</span>
                    <span className="ml-auto" />
                    <AsOf secs={r.asOf} />
                  </div>
                  {(all ? r.hits : r.hits.slice(0, FEW)).map((hit) => (
                    <Line key={hit.line} hit={hit} onClick={() => onLine(r.nodeId, r.version, hit.line)} />
                  ))}
                  {more > 0 && !all && (
                    <button type="button" className="mt-0.5 text-sky-400 hover:underline" onClick={() => setOpen((prev) => new Set([...prev, r.nodeId]))}>
                      {t("lookup.more", { n: more })}
                    </button>
                  )}
                  {(all || more <= 0) && r.total > r.hits.length && <p className="mt-0.5 text-slate-500">{t("lookup.not_all", { n: r.total - r.hits.length })}</p>}
                </li>
              );
            })}
            {shown.length === 0 && <li className="p-3 text-slate-500">{t("run.no_match")}</li>}
          </ul>
        </>
      )}
    </Frame>
  );
}

/** A line of a configuration with what it is inside of; a click shows it in the whole text. */
export function Line({ hit, onClick }: { hit: ConfigHit; onClick: () => void }) {
  return (
    <button type="button" className="flex w-full gap-2 rounded py-0.5 text-left font-mono text-[11px] hover:bg-slate-800/60" title={t("lookup.show_line")} onClick={onClick}>
      <span className="w-12 shrink-0 text-right tabular-nums text-slate-500">{hit.line}</span>
      <span className="min-w-0 break-all text-slate-300">
        {hit.section.length > 0 && <span className="text-slate-500">{hit.section.join(" > ")} &gt; </span>}
        {hit.text}
      </span>
    </button>
  );
}
