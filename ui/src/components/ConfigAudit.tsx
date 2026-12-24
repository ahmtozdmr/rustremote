import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorText, type AuditRule, type AuditRules, type AuditVerdict, type ConfigAudit as Audit, type ConfigKind } from "../api";
import { toCsv } from "../bulkRun";
import { CONFIG_KINDS, kindTitle, type DeviceHistory } from "../configBackup";
import { auditState } from "../deviceRead";
import { t } from "../i18n";
import { Frame, plain, primary, quiet } from "./BulkCommand";
import { Line } from "./ConfigSearch";
import { AsOf, chip, chipOn, Chip, when } from "./deviceParts";
import { input } from "./nodeFields";

type State = "bad" | "unsure" | "ok";
const STATES: State[] = ["bad", "unsure", "ok"];
const DOT: Record<State, string> = { bad: "bg-red-500", unsure: "bg-amber-400", ok: "bg-emerald-400" };

const ruleName = (rule: AuditRule) => rule.name || t(`audit.rule_${rule.id}`);

/** Simple rules over the newest stored configurations. */
export default function ConfigAudit({ tabs, devices, onLine, onClose }: { tabs: ReactNode; devices: DeviceHistory[]; onLine: (node: string, version: string, line?: number) => void; onClose: () => void }) {
  const [audit, setAudit] = useState<Audit | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [ruleId, setRuleId] = useState<string | null>(null);
  const [state, setState] = useState<State>("bad");
  const [editing, setEditing] = useState(false);
  const load = useCallback(() => {
    setAudit(null);
    api
      .configAudit()
      .then(setAudit)
      .catch((err) => setError(errorText(err)));
  }, []);
  useEffect(load, [load]);

  const byId = useMemo(() => new Map(devices.map((d) => [d.nodeId, d])), [devices]);
  /** Every device with the verdict of one rule. */
  const judged = (at: number) =>
    (audit?.devices ?? [])
      .flatMap((d) => {
        const device = byId.get(d.nodeId);
        const version = device?.versions.find((v) => v.id === d.version);
        const verdict = d.verdicts[at];
        return device && version && verdict ? [{ device, version, verdict, state: auditState(verdict) }] : [];
      })
      .sort((a, b) => a.device.name.localeCompare(b.device.name, undefined, { numeric: true }));

  if (editing)
    return (
      <Rules
        onClose={onClose}
        onDone={(changed) => {
          setEditing(false);
          if (changed) load();
        }}
      />
    );

  const rules = audit?.rules ?? [];
  const at = Math.max(0, rules.findIndex((r) => r.id === ruleId));
  const rule = rules[at];
  const mine = rule ? judged(at) : [];
  const count = (one: State) => mine.filter((j) => j.state === one).length;
  // A rule that everybody follows opens on what there is.
  const current = count(state) > 0 ? state : (STATES.find((one) => count(one) > 0) ?? state);
  const shown = mine.filter((j) => j.state === current);

  async function saveCsv() {
    setNote(null);
    setError(null);
    try {
      const path = await save({ defaultPath: t("audit.file_name"), filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!path) return;
      const heads = [t("audit.col_rule"), t("inv.col_name"), t("inv.col_host"), t("inv.col_kind"), t("run.status"), t("audit.col_why"), t("audit.col_as_of")];
      const rows = rules.flatMap((r, n) => judged(n).map((j) => [ruleName(r), j.device.name, j.device.host, kindTitle(j.device.kind), t(`audit.state_${j.state}`), reasons(j.verdict).join(" | "), when(j.version.checkedAt)]));
      await api.bulkRunSave(path, toCsv([heads, ...rows]));
      setNote(t("run.saved", { path }));
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p role="status" className={`mr-auto max-w-[36rem] text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? note ?? t("audit.note")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" className={plain} disabled={!audit?.devices.length || rules.length === 0} onClick={() => void saveCsv()}>{t("run.save")}</button>
          <button type="button" className={plain} onClick={() => setEditing(true)}>{t("audit.rules")}</button>
        </>
      }
    >
      {tabs}
      {!audit && !error && <p className="flex-1 text-slate-500">{t("lookup.busy")}</p>}
      {audit && rules.length === 0 && <p className="flex-1 text-slate-500">{t("audit.no_rules")}</p>}
      {rule && (
        <div className="flex min-h-0 flex-1 gap-3 text-xs">
          <ul className="min-h-0 w-64 shrink-0 overflow-y-auto rounded-lg border border-slate-800" data-audit-rules>
            {rules.map((r, n) => {
              const list = judged(n);
              const bad = list.filter((j) => j.state === "bad").length;
              const unsure = list.filter((j) => j.state === "unsure").length;
              return (
                <li key={r.id} className="border-b border-slate-800/60">
                  <button type="button" aria-pressed={r === rule} className={`flex w-full items-center gap-2 px-3 py-2 text-left ${r === rule ? "bg-sky-900/40" : "hover:bg-slate-800/60"}`} onClick={() => { setRuleId(r.id); setState("bad"); }}>
                    <span className={`h-2 w-2 shrink-0 rounded-full ${list.length === 0 ? "bg-slate-700" : bad > 0 ? DOT.bad : unsure > 0 ? DOT.unsure : DOT.ok}`} />
                    <span className="min-w-0 flex-1 truncate" title={ruleName(r)}>{ruleName(r)}</span>
                    <span className="shrink-0 tabular-nums text-slate-500">{list.length === 0 ? "–" : t("audit.of", { n: list.length - bad - unsure, all: list.length })}</span>
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="flex min-w-0 flex-1 flex-col gap-2">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="mr-1 text-sm font-semibold">{ruleName(rule)}</span>
              {STATES.map((one) => (
                <Chip key={one} on={current === one} label={t(`audit.state_${one}`)} n={count(one)} dot={DOT[one]} onClick={() => setState(one)} />
              ))}
            </div>
            <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800" data-audit-devices>
              {shown.map((j) => (
                <li key={j.device.nodeId} className="border-b border-slate-800/60 px-3 py-2 [content-visibility:auto]">
                  <div className="flex items-center gap-2">
                    <button type="button" className="truncate font-medium text-slate-200 hover:underline" title={t("config.whole")} onClick={() => onLine(j.device.nodeId, j.version.id)}>{j.device.name}</button>
                    <span className="truncate font-mono text-slate-500">{j.device.host}</span>
                    <span className="shrink-0 text-slate-500">{kindTitle(j.device.kind)}</span>
                    <span className="ml-auto" />
                    <AsOf secs={j.version.checkedAt} />
                  </div>
                  {j.verdict.unsure && <p className="mt-0.5 text-amber-400">{t("audit.half")}</p>}
                  {j.verdict.findings.map((f, n) =>
                    f.type === "present" ? (
                      <div key={n} className="mt-0.5">
                        <span className="text-slate-400">{t("audit.present")}</span>
                        <Line hit={f.hit} onClick={() => onLine(j.device.nodeId, j.version.id, f.hit.line)} />
                      </div>
                    ) : (
                      <p key={n} className="mt-0.5 text-slate-400">
                        {t("audit.missing")} <code className="select-text break-all rounded bg-slate-800 px-1 text-slate-300">{f.pattern}</code>
                      </p>
                    ),
                  )}
                </li>
              ))}
              {shown.length === 0 && <li className="p-3 text-slate-500">{t("audit.not_for_these")}</li>}
            </ul>
          </div>
        </div>
      )}
    </Frame>
  );
}

const reasons = (verdict: AuditVerdict): string[] => [
  ...(verdict.unsure ? [t("audit.half")] : []),
  ...verdict.findings.map((f) => (f.type === "present" ? `${t("audit.present")} ${[...f.hit.section, f.hit.text].join(" > ")}` : `${t("audit.missing")} ${f.pattern}`)),
];

const lines = (text: string) => text.split("\n").filter((line) => line.trim());

/** Which rules are checked, and the person's own ones. */
function Rules({ onDone, onClose }: { onDone: (changed: boolean) => void; onClose: () => void }) {
  const [builtIn, setBuiltIn] = useState<AuditRule[]>([]);
  const [rules, setRules] = useState<AuditRules | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [id, setId] = useState<string | null>(null);
  const [kind, setKind] = useState<ConfigKind>("huawei");
  useEffect(() => {
    api
      .auditRules()
      .then((list) => {
        setBuiltIn(list.builtIn);
        setRules(list.rules);
        setId(list.builtIn[0]?.id ?? null);
      })
      .catch((err) => setError(errorText(err)));
  }, []);
  const own = rules?.own.find((r) => r.id === id);
  const rule = own ?? builtIn.find((r) => r.id === id);

  const change = (next: Partial<AuditRule>) => setRules((prev) => prev && { ...prev, own: prev.own.map((r) => (r.id === id ? { ...r, ...next } : r)) });
  const add = (from: AuditRule | null) => {
    const next: AuditRule = { id: crypto.randomUUID(), name: from ? ruleName(from) : "", parts: from ? structuredClone(from.parts) : {} };
    setRules((prev) => prev && { ...prev, own: [...prev.own, next] });
    setId(next.id);
  };
  const toggle = (one: string) => setRules((prev) => prev && { ...prev, off: prev.off.includes(one) ? prev.off.filter((x) => x !== one) : [...prev.off, one] });

  async function store() {
    if (!rules) return;
    setError(null);
    try {
      await api.auditRulesSave(rules);
      onDone(true);
    } catch (err) {
      setError(errorText(err));
    }
  }

  const row = (r: AuditRule, box: ReactNode) => (
    <li key={r.id} className={`flex items-center gap-2 border-b border-slate-800/60 px-3 py-1.5 ${r.id === id ? "bg-sky-900/40" : "hover:bg-slate-800/60"}`}>
      {box}
      <button type="button" aria-pressed={r.id === id} className="min-w-0 flex-1 truncate text-left" onClick={() => setId(r.id)}>
        {(r.name || !rules?.own.includes(r) ? ruleName(r) : "") || t("audit.unnamed")}
      </button>
    </li>
  );
  const part = rule?.parts[kind];
  const area = (field: "must" | "must_not") => (
    <label className="flex min-h-0 flex-1 flex-col gap-1">
      <span className="text-slate-300">{t(`audit.${field}`)}</span>
      <textarea
        key={`${id} ${kind}`}
        className={`${input} min-h-0 flex-1 resize-none whitespace-pre font-mono text-[11px] leading-[1.6]`}
        spellCheck={false}
        readOnly={!own}
        defaultValue={part?.[field].join("\n") ?? ""}
        data-audit-lines={field}
        onChange={(e) => change({ parts: { ...own?.parts, [kind]: { must: [], must_not: [], ...own?.parts[kind], [field]: lines(e.target.value) } } })}
      />
    </label>
  );
  return (
    <Frame
      title={t("audit.rules_title")}
      onClose={onClose}
      footer={
        <>
          <p className="mr-auto select-text text-xs text-red-400">{error}</p>
          <button type="button" className={quiet} onClick={() => onDone(false)}>{t("common.cancel_btn")}</button>
          <button type="button" className={primary} disabled={!rules} onClick={() => void store()}>{t("common.save")}</button>
        </>
      }
    >
      <div className="flex min-h-0 flex-1 gap-3 text-xs">
        <div className="flex w-64 shrink-0 flex-col gap-2">
          <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800">
            {builtIn.map((r) => row(r, <input type="checkbox" aria-label={ruleName(r)} checked={!rules?.off.includes(r.id)} onChange={() => toggle(r.id)} />))}
            {rules?.own.map((r) => row(r, <span className="w-3 shrink-0 text-center text-sky-400">•</span>))}
          </ul>
          <button type="button" className={plain} disabled={!rules} onClick={() => add(null)}>{t("audit.new")}</button>
        </div>
        {rule && (
          <div className="flex min-w-0 flex-1 flex-col gap-2">
            {own ? (
              <div className="flex items-center gap-2">
                <input className={`${input} py-1`} placeholder={t("audit.name")} aria-label={t("audit.name")} value={own.name} maxLength={300} onChange={(e) => change({ name: e.target.value })} data-audit-name />
                <button type="button" className={`${plain} text-red-400`} onClick={() => { setRules((prev) => prev && { ...prev, own: prev.own.filter((r) => r.id !== id) }); setId(builtIn[0]?.id ?? null); }}>{t("common.delete")}</button>
              </div>
            ) : (
              <div className="flex items-center gap-2">
                <span className="min-w-0 flex-1 truncate text-sm font-semibold">{ruleName(rule)}</span>
                <button type="button" className={plain} onClick={() => add(rule)}>{t("audit.copy")}</button>
              </div>
            )}
            <div className="flex flex-wrap gap-1.5">
              {CONFIG_KINDS.map((k) => {
                const filled = (rule.parts[k]?.must.length ?? 0) + (rule.parts[k]?.must_not.length ?? 0) > 0;
                return (
                  <button key={k} type="button" aria-pressed={k === kind} className={`${chip} ${k === kind ? chipOn : "border-slate-700"} ${filled ? "" : "opacity-50"}`} onClick={() => setKind(k)}>
                    {kindTitle(k)}
                  </button>
                );
              })}
            </div>
            {area("must")}
            {area("must_not")}
            <p className="leading-relaxed text-slate-500">{t("audit.syntax")}</p>
          </div>
        )}
      </div>
    </Frame>
  );
}
