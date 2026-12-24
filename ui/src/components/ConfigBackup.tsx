import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type ConfigDiff, type ConfigKind, type ConfigVersion, type PlannedHost, type Tree, type TreeNode } from "../api";
import { canRun, repeated } from "../bulkRun";
import { baseOf, CONFIG_COMMANDS, CONFIG_KINDS, configFileName, groupOfReport, guessKinds, histories, kindTitle, REPORT_GROUPS, type DeviceHistory, type ReportGroup } from "../configBackup";
import { clearConfigRun, startConfigRun, stopConfigRun, useConfigRun, type ConfigRow, type ConfigRun } from "../configRunStore";
import { getLang, t, useLang } from "../i18n";
import { hostsOf } from "../selection";
import { danger, Frame, plain, primary, PROBLEMS, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import { input } from "./nodeFields";

/** What the window starts with. */
export interface ConfigBackupStart {
  /** Rows to back up, folders stand for the hosts in them; none = every device that is known. */
  ids: string[];
  /** Show what is stored instead of the list to confirm; for one host only if it has something. */
  stored?: boolean;
  /** Show the run that is there. */
  results?: boolean;
}

interface Props {
  start: ConfigBackupStart;
  tree: Tree;
  onClose: () => void;
}

type View = { name: "stored"; node?: string; version?: string } | { name: "plan"; ids: string[] } | { name: "results" };

const PARALLEL = 5;
const DAY = 24 * 3600;
const chip = "rounded-full border px-2 py-0.5 text-xs";
const chipOn = "border-sky-500 bg-sky-900/60 text-sky-200";
/** Colours and signs of the lines of a difference. */
const MARK = {
  same: { sign: " ", row: "text-slate-400" },
  added: { sign: "+", row: "bg-emerald-900/40 text-emerald-300" },
  removed: { sign: "−", row: "bg-red-900/40 text-red-300" },
};

const when = (secs: number) => new Date(secs * 1000).toLocaleString(getLang(), { dateStyle: "medium", timeStyle: "short" });

function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(0)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

function Counts({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="shrink-0 tabular-nums">
      <span className="text-emerald-400">+{added}</span> <span className="text-red-400">−{removed}</span>
    </span>
  );
}

/** Back up device configurations, see what is stored and what changed. */
export default function ConfigBackup({ start, tree, onClose }: Props) {
  useLang();
  const run = useConfigRun();
  const [versions, setVersions] = useState<ConfigVersion[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View | null>(start.results || run?.running ? { name: "results" } : null);
  const load = useCallback(
    () =>
      api
        .configBackupList()
        .then(setVersions)
        .catch((err) => {
          setError(errorText(err));
          setVersions([]);
        }),
    [],
  );
  const running = !!run?.running;
  // Also when a run ends: it has stored something.
  useEffect(() => void load(), [load, running]);
  const nodes = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const devices = useMemo(() => histories(versions ?? [], nodes), [versions, nodes]);

  // One host shows its history if there is one; everything else its list.
  const only = start.ids.length === 1 ? start.ids[0] : undefined;
  const first: View = start.stored && (!only || devices.some((d) => d.nodeId === only)) ? { name: "stored", node: only } : { name: "plan", ids: start.ids };
  const shown = view ?? (versions ? first : null);

  if (!shown)
    return (
      <Frame title={t("config.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        <p className="flex-1 text-slate-500">{t("config.loading")}</p>
      </Frame>
    );
  if (shown.name === "results" && run)
    return (
      <Results
        run={run}
        onClose={onClose}
        onShow={(node, version) => setView({ name: "stored", node, version })}
        onStored={() => setView({ name: "stored" })}
        onAgain={(ids) => setView({ name: "plan", ids })}
      />
    );
  if (shown.name === "plan")
    return (
      <Plan
        key={shown.ids.join()}
        ids={shown.ids}
        tree={tree}
        devices={devices}
        onClose={onClose}
        onStored={() => setView({ name: "stored" })}
        onStarted={() => setView({ name: "results" })}
      />
    );
  return (
    <Stored
      devices={devices}
      loading={!versions}
      error={error}
      start={shown.name === "stored" ? shown : {}}
      onClose={onClose}
      onChanged={load}
      onResults={run ? () => setView({ name: "results" }) : null}
      onPlan={(ids) => setView({ name: "plan", ids })}
    />
  );
}

/** The devices and their kind, before anything is sent. */
function Plan({ ids, tree, devices, onClose, onStored, onStarted }: { ids: string[]; tree: Tree; devices: DeviceHistory[]; onClose: () => void; onStored: () => void; onStarted: () => void }) {
  const hosts = useMemo(() => (ids.length > 0 ? hostsOf(tree, ids) : tree.nodes).filter(canRun), [tree, ids]);
  // What worked the last time is right; the name is only a guess.
  const guessed = useMemo(() => {
    const kinds = guessKinds(tree, hosts);
    for (const device of devices) if (hosts.some((h) => h.id === device.nodeId)) kinds.set(device.nodeId, device.kind);
    return kinds;
  }, [tree, hosts, devices]);
  const [chosenKinds, setChosenKinds] = useState<ReadonlyMap<string, ConfigKind>>(new Map());
  const [off, setOff] = useState<ReadonlySet<string>>(new Set());
  const [on, setOn] = useState<ReadonlySet<string>>(new Set());
  const [plans, setPlans] = useState<ReadonlyMap<string, PlannedHost>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const [unknownOpen, setUnknownOpen] = useState(false);
  const kindOf = (id: string) => chosenKinds.get(id) ?? guessed.get(id);

  // Rows keep their place when a kind is chosen.
  const known = hosts.filter((h) => guessed.has(h.id));
  const unknown = hosts.filter((h) => !guessed.has(h.id));
  const openUnknown = unknownOpen || (known.length === 0 && unknown.length > 0 && ids.length > 0);

  // Address and user are looked up for hosts that can be chosen, not for all.
  const wanted = hosts.filter((h) => kindOf(h.id) && !plans.has(h.id)).map((h) => h.id);
  const wantedKey = wanted.join();
  useEffect(() => {
    if (wanted.length === 0) return;
    let gone = false;
    api
      .bulkRunPlan(wanted)
      .then((list) => !gone && setPlans((prev) => new Map([...prev, ...list.map((p) => [p.id, p] as const)])))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
    // The key stands for the list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKey]);

  const ready = hosts.filter((h) => kindOf(h.id) && plans.get(h.id) && !plans.get(h.id)!.problem);
  const again = repeated(ready.map((h) => plans.get(h.id)!));
  const isOn = (id: string) => on.has(id) || (!off.has(id) && !again.has(id));
  const chosen = ready.filter((h) => isOn(h.id));
  const toggle = (id: string) => {
    const next = !isOn(id);
    const change = (add: boolean) => (prev: ReadonlySet<string>) => {
      const set = new Set(prev);
      if (add) set.add(id);
      else set.delete(id);
      return set;
    };
    setOn(change(next));
    setOff(change(!next));
  };
  const setKind = (list: TreeNode[], kind: string) =>
    setChosenKinds((prev) => {
      const next = new Map(prev);
      for (const host of list) {
        if (kind) next.set(host.id, kind as ConfigKind);
        else next.delete(host.id);
      }
      return next;
    });
  const commands = [...new Set(chosen.map((h) => kindOf(h.id)!))];

  function go() {
    void startConfigRun(
      chosen.map((h) => {
        const { id, host, port, username } = plans.get(h.id)!;
        return { id, host, port, username, kind: kindOf(id)! };
      }),
      new Map(hosts.map((h) => [h.id, h.name])),
      PARALLEL,
    );
    onStarted();
  }

  const kindSelect = (value: string, label: string, onChange: (kind: string) => void, empty: string) => (
    <select className={`${input} shrink-0 text-xs`} style={{ width: "10rem", paddingBlock: "0.125rem" }} aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
      {(!value || empty) && <option value="">{empty || t("config.choose_kind")}</option>}
      {CONFIG_KINDS.map((kind) => (
        <option key={kind} value={kind}>
          {kindTitle(kind)}
        </option>
      ))}
    </select>
  );
  const row = (host: TreeNode) => {
    const kind = kindOf(host.id);
    const plan = plans.get(host.id);
    const usable = !!kind && !!plan && !plan.problem;
    return (
      <li key={host.id} className="flex items-center gap-2 px-3 py-1 hover:bg-slate-800/60 [content-visibility:auto]">
        <label className="flex min-w-0 flex-1 items-center gap-2">
          <input type="checkbox" disabled={!usable} checked={usable && isOn(host.id)} onChange={() => toggle(host.id)} />
          <span className="w-48 shrink-0 truncate" title={host.name}>{host.name}</span>
          <span className="w-52 shrink-0 truncate font-mono text-slate-400">
            {plan?.username && `${plan.username}@`}
            {plan?.host || host.host}
          </span>
          {plan?.problem && <span className="truncate text-amber-400">{t(PROBLEMS.has(plan.problem) ? `run.problem_${plan.problem}` : "run.problem_other")}</span>}
          {again.has(host.id) && <span className="truncate text-amber-400">{t("run.repeated")}</span>}
        </label>
        {kindSelect(kind ?? "", t("config.kind_of", { name: host.name }), (next) => setKind([host], next), guessed.has(host.id) ? "" : t("config.choose_kind"))}
      </li>
    );
  };

  return (
    <Frame
      title={t("config.plan_title")}
      onClose={onClose}
      side={devices.length > 0 && <button type="button" className={plain} onClick={onStored}>{t("config.stored_button", { n: devices.length })}</button>}
      footer={
        <>
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.read_only")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.cancel_btn")}</button>
          <button type="button" data-config-go className={primary} disabled={chosen.length === 0 || wanted.length > 0} onClick={(e) => e.detail <= 1 && go()}>
            {t("config.go", { n: chosen.length })}
          </button>
        </>
      }
    >
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-plan>
        {known.length > 0 && <ul className="py-1">{known.map(row)}</ul>}
        {hosts.length === 0 && <p className="p-3 text-slate-500">{t("config.no_hosts")}</p>}
        {known.length === 0 && ids.length === 0 && hosts.length > 0 && <p className="p-3 text-slate-500">{t("config.none_known")}</p>}
        {unknown.length > 0 && (
          <>
            <div className="flex items-center gap-2 border-y border-slate-800 bg-slate-900 px-3 py-1.5 text-slate-400">
              <span className="mr-auto">{t("config.unknown", { n: unknown.length })}</span>
              {openUnknown ? (
                kindSelect("", t("config.kind_for_all"), (kind) => kind && setKind(unknown, kind), t("config.kind_for_all"))
              ) : (
                <button type="button" className="rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800" onClick={() => setUnknownOpen(true)}>{t("config.unknown_show")}</button>
              )}
            </div>
            {openUnknown && <ul className="py-1">{unknown.map(row)}</ul>}
          </>
        )}
      </div>
      {commands.length > 0 && (
        <p className="shrink-0 text-xs leading-relaxed text-slate-500" data-config-commands>
          {t("config.sent")}{" "}
          {commands.map((kind, n) => (
            <span key={kind}>
              {n > 0 && ", "}
              {kindTitle(kind)} <code className="rounded bg-slate-800 px-1 text-slate-300">{CONFIG_COMMANDS[kind]}</code>
            </span>
          ))}
        </p>
      )}
    </Frame>
  );
}

const DOT: Record<ReportGroup | "running" | "waiting", string> = {
  changed: "bg-amber-400",
  failed: "bg-red-500",
  first: "bg-sky-400",
  same: "bg-emerald-400",
  running: "animate-pulse bg-sky-400",
  waiting: "bg-slate-700",
};
const groupOf = (row: ConfigRow) => (row.report ? groupOfReport(row.report) : row.state === "running" ? "running" : "waiting");

/** Why there is no configuration, or what to know about it. */
function reason({ report }: ConfigRow): string | null {
  if (!report) return null;
  if (report.error) return errorText(report.error);
  if (report.state === "question") return t("run.question", { text: report.answer ?? "" });
  if (report.state === "not_config") return t("config.not_config");
  if (report.state === "too_long") return t("config.too_long");
  if (report.state === "no_prompt") return t("run.no_prompt");
  if (report.state === "timeout" || report.state === "closed") return t("config.cut_off");
  if (report.cut) return t("config.no_end");
  return null;
}

function reportText({ report, state }: ConfigRow): string {
  if (!report) return t(state === "running" ? "run.state_running" : "run.state_waiting");
  switch (report.state) {
    case "first":
    case "same":
    case "changed":
    case "not_config":
    case "too_long":
    case "not_stored":
      return t(`config.state_${report.state}`);
    default:
      return t(`run.state_${report.state}`);
  }
}

function Results({ run, onClose, onShow, onStored, onAgain }: {
  run: ConfigRun;
  onClose: () => void;
  onShow: (node: string, version: string) => void;
  onStored: () => void;
  onAgain: (ids: string[]) => void;
}) {
  const [filter, setFilter] = useState<ReportGroup | null>(null);
  const { rows } = run;
  const finished = rows.filter((r) => r.report).length;
  const count = (group: ReportGroup) => rows.filter((r) => groupOf(r) === group).length;
  const failed = rows.filter((r) => groupOf(r) === "failed");
  const rank = (row: ConfigRow) => {
    const at = REPORT_GROUPS.indexOf(groupOf(row) as ReportGroup);
    return at < 0 ? REPORT_GROUPS.length : at;
  };
  const shown = rows.filter((r) => !filter || groupOf(r) === filter);
  // In the order of the list while it runs, what matters first when it is done.
  if (!run.running) shown.sort((a, b) => rank(a) - rank(b));
  return (
    <Frame
      title={run.running ? t("config.running_title", { done: finished, n: rows.length }) : t("config.done_title", { n: rows.length })}
      onClose={onClose}
      side={run.running && <button type="button" className={danger} disabled={run.stopping} onClick={stopConfigRun}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>}
      footer={
        <>
          {!run.running && (
            <>
              <button type="button" className={quiet} onClick={() => { clearConfigRun(); onStored(); }}>{t("config.all_stored")}</button>
              {failed.length > 0 && <button type="button" className={plain} onClick={() => onAgain(failed.map((r) => r.id))}>{t("config.again", { n: failed.length })}</button>}
            </>
          )}
          <button type="button" className={run.running ? plain : primary} onClick={onClose}>{t(run.running ? "run.background" : "common.close")}</button>
        </>
      }
    >
      <div className="h-1 shrink-0 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={finished} aria-valuemax={rows.length}>
        <div className="h-full bg-sky-500 transition-[width]" style={{ width: `${(100 * finished) / Math.max(1, rows.length)}%` }} />
      </div>
      {run.error && <p className="shrink-0 select-text text-red-400">{run.error}</p>}
      <div className="flex shrink-0 flex-wrap items-center gap-1.5">
        <button type="button" aria-pressed={!filter} className={`${chip} ${!filter ? chipOn : "border-slate-700"}`} onClick={() => setFilter(null)}>
          {t("run.filter_all")} {rows.length}
        </button>
        {REPORT_GROUPS.map((group) => (
          <button key={group} type="button" aria-pressed={filter === group} className={`${chip} ${filter === group ? chipOn : "border-slate-700"} ${count(group) === 0 ? "opacity-50" : ""}`} onClick={() => setFilter(filter === group ? null : group)}>
            <span className={`mr-1.5 inline-block h-2 w-2 rounded-full ${DOT[group]}`} />
            {t(`config.group_${group}`)} {count(group)}
          </button>
        ))}
      </div>
      <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-results>
        {shown.map((row) => {
          const why = reason(row);
          const { report } = row;
          return (
            <li key={row.id} className="border-b border-slate-800/60 px-3 py-1.5 [content-visibility:auto]">
              <div className="flex items-center gap-3">
                <span className="flex w-52 shrink-0 items-center gap-2">
                  <span className={`h-2 w-2 shrink-0 rounded-full ${DOT[groupOf(row)]}`} />
                  <span className="truncate" title={row.name}>{row.name}</span>
                </span>
                <span className="w-40 shrink-0 truncate font-mono text-slate-500">{row.host}</span>
                <span className="w-36 shrink-0 truncate">{reportText(row)}</span>
                {report?.state === "changed" && <Counts added={report.added} removed={report.removed} />}
                {report?.version && (
                  <button type="button" className="ml-auto shrink-0 rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800" onClick={() => onShow(row.id, report.version!)}>
                    {t(report.state === "changed" ? "config.show_diff" : "config.show")}
                  </button>
                )}
              </div>
              {why && <p className="mt-1 select-text whitespace-pre-wrap pl-4 text-amber-300">{why}</p>}
              {report?.answer && report.state !== "question" && (
                <pre className="mt-1 select-text overflow-x-auto rounded border border-slate-800 bg-slate-950 p-2 font-mono text-[11px] text-slate-300">{report.answer}</pre>
              )}
            </li>
          );
        })}
        {shown.length === 0 && <li className="p-3 text-slate-500">{t("run.no_match")}</li>}
      </ul>
    </Frame>
  );
}

const AGES = [0, 1, 7, 30];

/** Everything that is stored: devices on the left, the versions of one on the right. */
function Stored({ devices, loading, error, start, onClose, onChanged, onResults, onPlan }: {
  devices: DeviceHistory[];
  loading: boolean;
  error: string | null;
  start: { node?: string; version?: string };
  onClose: () => void;
  onChanged: () => Promise<void>;
  onResults: (() => void) | null;
  onPlan: (ids: string[]) => void;
}) {
  const [query, setQuery] = useState("");
  const [days, setDays] = useState(0);
  const [node, setNode] = useState(start.node);
  const [version, setVersion] = useState(start.version);
  const shown = useMemo(() => {
    const wanted = query.trim().toLocaleLowerCase();
    const since = days > 0 ? Date.now() / 1000 - days * DAY : null;
    return devices.filter((d) => (since === null || (d.changedAt ?? 0) >= since) && (!wanted || `${d.name}\n${d.host}\n${kindTitle(d.kind)}`.toLocaleLowerCase().includes(wanted)));
  }, [devices, query, days]);
  const device = devices.find((d) => d.nodeId === node) ?? shown[0];
  const inTree = devices.filter((d) => d.inTree);
  const total = devices.reduce((sum, d) => sum + d.versions.reduce((s, v) => s + v.stored, 0), 0);
  const selected = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    selected.current?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      side={onResults && <button type="button" className={plain} onClick={onResults}>{t("run.last_results")}</button>}
      footer={
        <>
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.space", { n: devices.length, size: size(total) })}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" className={plain} onClick={() => onPlan([])}>{t("config.other_devices")}</button>
          <button type="button" className={primary} disabled={inTree.length === 0} onClick={() => onPlan(inTree.map((d) => d.nodeId))}>{t("config.back_up_all", { n: inTree.length })}</button>
        </>
      }
    >
      <div className="flex min-h-0 flex-1 gap-3">
        <div className="flex w-72 shrink-0 flex-col gap-2">
          <input className={`${input} py-1 text-xs`} type="search" placeholder={t("config.search")} aria-label={t("config.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
          <select className={`${input} py-1 text-xs`} aria-label={t("config.age")} value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {AGES.map((n) => (
              <option key={n} value={n}>
                {n === 0 ? t("config.age_all") : n === 1 ? t("config.age_day") : t("config.age_days", { n })}
              </option>
            ))}
          </select>
          <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-devices>
            {shown.map((d) => (
              <li key={d.nodeId} className="border-b border-slate-800/60 [content-visibility:auto]">
                <button
                  type="button"
                  ref={d === device ? selected : undefined}
                  aria-pressed={d === device}
                  className={`w-full px-3 py-1.5 text-left ${d === device ? "bg-sky-900/40" : "hover:bg-slate-800/60"}`}
                  onClick={() => {
                    setNode(d.nodeId);
                    setVersion(undefined);
                  }}
                >
                  <span className="flex items-center gap-2">
                    <span className="truncate font-medium text-slate-200">{d.name}</span>
                    <span className="ml-auto shrink-0 text-[10px] text-slate-500">{kindTitle(d.kind)}</span>
                  </span>
                  <span className="block truncate text-slate-500">
                    {d.changedAt ? t("config.changed_at", { when: when(d.changedAt) }) : t("config.no_change")}
                    {!d.inTree && <span className="text-amber-400"> · {t("config.gone")}</span>}
                  </span>
                </button>
              </li>
            ))}
            {shown.length === 0 && !loading && <li className="p-3 leading-relaxed text-slate-500">{t(devices.length === 0 ? "config.empty" : "run.no_match")}</li>}
          </ul>
        </div>
        {device && <Device key={device.nodeId} device={device} version={device.nodeId === node ? version : undefined} onPlan={() => onPlan([device.nodeId])} onChanged={onChanged} />}
      </div>
    </Frame>
  );
}

function Device({ device, version, onPlan, onChanged }: { device: DeviceHistory; version?: string; onPlan: () => void; onChanged: () => Promise<void> }) {
  const { versions } = device;
  const [id, setId] = useState(version);
  const [base, setBase] = useState<string | null>(null);
  const [whole, setWhole] = useState(false);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const current = versions.find((v) => v.id === id) ?? versions[0]!;
  const before = versions.find((v) => v.id === base && v.id !== current.id) ?? baseOf(versions, current.id);
  const previous = baseOf(versions, current.id);
  const diffing = !whole && !!before;

  async function saveText() {
    setNote(null);
    try {
      // A configuration holds password hashes; the vault keeps them encrypted, a file does not.
      const ok = await ask(t("config.save_warning"), { title: "RustRemote", kind: "warning", okLabel: t("config.save_ok"), cancelLabel: t("common.cancel") });
      if (!ok) return;
      const path = await save({ defaultPath: configFileName(device.name, current.takenAt), filters: [{ name: "TXT", extensions: ["txt", "cfg", "conf"] }] });
      if (!path) return;
      await api.bulkRunSave(path, await api.configBackupText(current.id));
      setNote({ ok: true, text: t("run.saved", { path }) });
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  async function remove(ids: string[], question: string) {
    if (!(await confirmDelete(question))) return;
    setNote(null);
    try {
      await api.configBackupDelete(ids);
      setId(undefined);
      await onChanged();
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  const label = (v: ConfigVersion) => `${when(v.takenAt)}${v.complete ? "" : ` (${t("config.half")})`}`;
  const small = "rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800 disabled:opacity-40";
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2 text-xs" data-config-device>
      <div className="flex items-center gap-2">
        <span className="truncate text-sm font-semibold">{device.name}</span>
        <span className="truncate font-mono text-slate-500">{device.host}</span>
        <span className="ml-auto shrink-0 text-slate-500">{t("config.checked_at", { when: when(device.checkedAt) })}</span>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <select className={`${input} text-xs`} style={{ width: "auto", paddingBlock: "0.25rem" }} aria-label={t("config.version")} value={current.id} onChange={(e) => setId(e.target.value)}>
          {versions.map((v) => (
            <option key={v.id} value={v.id}>
              {label(v)}
            </option>
          ))}
        </select>
        {before && (
          <span className="flex overflow-hidden rounded-md border border-slate-700">
            {[false, true].map((all) => (
              <button key={String(all)} type="button" aria-pressed={whole === all} className={`px-2 py-1 ${whole === all ? "bg-sky-900/60 text-sky-200" : "hover:bg-slate-800"}`} onClick={() => setWhole(all)}>
                {t(all ? "config.whole" : "config.diff")}
              </button>
            ))}
          </span>
        )}
        {diffing && versions.length > 2 && (
          <label className="flex items-center gap-1.5 text-slate-400">
            {t("config.against")}
            <select className={`${input} text-xs`} style={{ width: "auto", paddingBlock: "0.25rem" }} value={before.id} onChange={(e) => setBase(e.target.value)}>
              {versions
                .filter((v) => v.id !== current.id)
                .map((v) => (
                  <option key={v.id} value={v.id}>
                    {label(v)}
                  </option>
                ))}
            </select>
          </label>
        )}
        <span className="ml-auto flex gap-1.5">
          <button type="button" className={small} disabled={!device.inTree} onClick={onPlan}>{t("config.back_up")}</button>
          <button type="button" className={small} onClick={() => void saveText()}>{t("config.save")}</button>
          <button type="button" className={`${small} text-red-400`} onClick={() => void remove(versions.map((v) => v.id), t("config.delete_all_confirm", { n: versions.length, name: device.name }))}>{t("common.delete")}</button>
        </span>
      </div>
      {previous && current.added !== null && !base && (
        <p className="text-slate-400">{t("config.between", { from: when(previous.checkedAt), to: when(current.takenAt) })}</p>
      )}
      {current.note && <p className="select-text text-slate-400">{t("config.note")} <span className="font-mono text-slate-300">{current.note}</span></p>}
      {!current.complete && <p className="text-amber-400">{t("config.no_end")}</p>}
      {current.kind === "fortigate" && diffing && <p className="text-slate-500">{t("config.fortigate_secrets")}</p>}
      {note && <p role="status" className={`select-text ${note.ok ? "text-slate-400" : "text-red-400"}`}>{note.text}</p>}
      {diffing ? <Difference key={`${before.id} ${current.id}`} old={before.id} now={current.id} /> : <WholeText key={current.id} version={current} />}
    </div>
  );
}

const box = "min-h-0 flex-1 select-text overflow-auto rounded-lg border border-slate-800 bg-slate-950 font-mono text-[11px] leading-[1.5]";

function Difference({ old, now }: { old: string; now: string }) {
  const [diff, setDiff] = useState<ConfigDiff | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    api
      .configBackupDiff(old, now)
      .then((d) => !gone && setDiff(d))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [old, now]);
  const text = useMemo(
    () => diff?.parts.map((p) => [`@@ ${p.section.join(" > ")}`, ...p.lines.map((l) => `${{ same: " ", added: "+", removed: "-" }[l.change]}${l.text}`)].join("\n")).join("\n") ?? "",
    [diff],
  );
  if (error) return <p className="flex-1 select-text text-red-400">{error}</p>;
  if (!diff) return <p className="flex-1 text-slate-500">{t("config.loading")}</p>;
  return (
    <>
      <div className="flex shrink-0 items-center gap-2 text-slate-400">
        <Counts added={diff.added} removed={diff.removed} />
        {text && <CopyButton text={text} />}
        {diff.cut && <span className="text-amber-400">{t("config.diff_cut")}</span>}
      </div>
      <div className={box} data-config-diff>
        {diff.parts.length === 0 && <p className="p-3 font-sans text-slate-500">{t("config.diff_none")}</p>}
        {diff.parts.map((part, n) => (
          <div key={n} className="w-max min-w-full border-b border-slate-800 [content-visibility:auto]">
            {(part.section.length > 0 || n > 0) && <p className="bg-slate-900 px-3 py-0.5 text-sky-400">{part.section.join(" › ") || "⋯"}</p>}
            {part.lines.map((line, i) => (
              <div key={i} className={`flex ${MARK[line.change].row}`}>
                <span aria-hidden="true" className="w-12 shrink-0 select-none pr-2 text-right text-slate-600">{line.new ?? line.old}</span>
                <span className="w-4 shrink-0 select-none">{MARK[line.change].sign}</span>
                <span className="whitespace-pre pr-3">{line.text}</span>
              </div>
            ))}
          </div>
        ))}
      </div>
    </>
  );
}

function WholeText({ version }: { version: ConfigVersion }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    api
      .configBackupText(version.id)
      .then((all) => !gone && setText(all))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [version.id]);
  if (error) return <p className="flex-1 select-text text-red-400">{error}</p>;
  return (
    <>
      <div className="flex shrink-0 items-center gap-2 text-slate-400">
        {t("config.lines", { n: version.lines, size: size(version.bytes), stored: size(version.stored) })}
        {text && <CopyButton text={text} />}
      </div>
      <pre className={`${box} p-3 text-slate-200`} data-config-text>{text ?? t("config.loading")}</pre>
    </>
  );
}
