import { useEffect, useMemo, useState, type ReactNode } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorText, type ConfigKind, type DailyBackup, type PlannedHost, type Tree, type TreeNode } from "../api";
import { canRun, repeated } from "../bulkRun";
import { CONFIG_COMMANDS, CONFIG_KINDS, kindTitle, knownKinds, REPORT_GROUPS, type DeviceHistory, type ReportGroup } from "../configBackup";
import { addToList, ALL, byFolder, daysAgo, dueDevices, inList, lastResult, listed, PROBLEMS as FAILURES, readable, readToday, setChosen, type LastResult, type Marks } from "../configList";
import { backUp, configNewsSeen, saveConfigList, stopConfigRun, useConfigList, useConfigRun, watchConfigRun, type ConfigRow } from "../configListStore";
import { configKind, deviceKinds, kindInfo, learnKinds, OTHER_KIND } from "../deviceKind";
import { t } from "../i18n";
import { searchNodes } from "../search";
import { hostsOf } from "../selection";
import AddHost, { type Choice } from "./AddHost";
import { danger, Frame, plain, primary, PROBLEMS, quiet } from "./BulkCommand";
import { Chip, Counts, small, when } from "./deviceParts";
import { input } from "./nodeFields";

/** What is set in the list while its window is open, also while another page of it is looked at. */
export interface ListState {
  /** Chosen in the tree: they come first, the others are not ticked. Folders stand for the hosts in them. */
  picked: string[];
  /** Those of them that are not kept in the list yet. They are once something is done with it. */
  draft: string[];
  ticks: ReadonlyMap<string, boolean>;
  kinds: ReadonlyMap<string, ConfigKind>;
  filter: ReportGroup | null;
}
export const listState = (picked: string[], failed?: boolean): ListState => ({ picked, draft: picked, ticks: new Map(), kinds: new Map(), filter: failed ? "failed" : null });

interface Props {
  tabs: ReactNode;
  tree: Tree;
  /** What is stored. */
  devices: DeviceHistory[];
  state: ListState;
  onState: (change: Partial<ListState>) => void;
  onShow: (node: string, version: string) => void;
  onClose: () => void;
}

const CHOICES = 8;
const GRID = "grid grid-cols-[1rem_0.5rem_minmax(10rem,1.4fr)_9rem_minmax(11rem,1.5fr)_6.5rem_4.5rem] items-center gap-x-3 px-3";
const DOT: Record<ReportGroup | "running" | "none", string> = {
  changed: "bg-amber-400",
  failed: "bg-red-500",
  first: "bg-sky-400",
  same: "bg-emerald-400",
  running: "animate-pulse bg-sky-400",
  none: "bg-slate-600",
};

/** What the device or the app says about it, for the run that is on the screen. */
function reason({ report }: ConfigRow): string | null {
  if (!report || report.state === "skipped" || report.state === "stopped") return null;
  if (report.problem === "held") return null;
  if (report.error) return errorText(report.error);
  if (report.state === "question") return t("run.question", { text: report.answer ?? "" });
  if (report.state === "not_config") return t("config.not_config");
  if (report.state === "too_long") return t("config.too_long");
  if (report.state === "no_prompt") return t("run.no_prompt");
  if (report.state === "timeout" || report.state === "closed") return t("config.cut_off");
  return report.cut ? t("config.no_end") : null;
}

/** The switches and firewalls that are backed up: put some in, press the button, see what came of each. */
export default function ConfigList(props: Props) {
  const list = useConfigList();
  const [read, setRead] = useState<Record<string, ConfigKind> | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => watchConfigRun(), []);
  useEffect(() => {
    api
      .deviceKinds()
      .then(setRead)
      .catch((err) => {
        setError(errorText(err));
        setRead({});
      });
  }, []);
  if (list && read) return <List {...props} list={list} read={read} />;
  return (
    <Frame title={t("config.title")} onClose={props.onClose} footer={<button type="button" className={primary} onClick={props.onClose}>{t("common.close")}</button>}>
      {props.tabs}
      <p className={`flex-1 ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.loading")}</p>
    </Frame>
  );
}

function List({ tabs, tree, devices, state, onState, onShow, onClose, list, read }: Props & { list: DailyBackup; read: Record<string, ConfigKind> }) {
  const { picked, draft, ticks, filter } = state;
  const run = useConfigRun();
  const first = useMemo(() => (picked.length > 0 ? new Set(hostsOf(tree, picked).map((h) => h.id)) : null), [tree, picked]);
  const [showUnknown, setShowUnknown] = useState(false);
  const [plans, setPlans] = useState<ReadonlyMap<string, PlannedHost>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const now = Date.now();

  // Somebody sees what the daily run found.
  const news = list.unseen.length > 0 || list.unseenProblem;
  useEffect(() => {
    if (news) void configNewsSeen().catch(() => undefined);
  }, [news]);

  const nodes = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const known = useMemo(() => knownKinds(tree, tree.nodes.filter(canRun), read), [tree, read]);
  const kinds = useMemo(() => new Map([...known, ...state.kinds]), [known, state.kinds]);
  const marks = useMemo(() => draft.reduce((all: Marks, id) => addToList(all, tree, id), list.marks), [draft, tree, list.marks]);
  const { devices: hosts, unknown } = useMemo(() => listed(tree, marks, kinds), [tree, marks, kinds]);
  const unknownOpen = showUnknown || hosts.length === 0;
  const stored = useMemo(() => new Map(devices.map((d) => [d.nodeId, d])), [devices]);
  const rows = new Map(run?.rows.map((row) => [row.id, row]));
  const results = new Map(hosts.map((h) => [h.id, lastResult(stored.get(h.id), list.tried[h.id], rows.get(h.id)?.report ?? null)]));

  // Address and user as they will be used.
  const wanted = hosts.filter((h) => !plans.has(h.id)).map((h) => h.id);
  const wantedKey = wanted.join();
  useEffect(() => {
    if (wanted.length === 0) return;
    let gone = false;
    api
      .bulkRunPlan(wanted)
      .then((found) => !gone && setPlans((prev) => new Map([...prev, ...found.map((p) => [p.id, p] as const)])))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
    // The key stands for the list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKey]);

  const usable = (id: string) => kinds.has(id) && !!plans.get(id) && !plans.get(id)!.problem;
  const again = repeated(hosts.flatMap((h) => plans.get(h.id) ?? []));
  const isOn = (id: string) => usable(id) && (ticks.get(id) ?? (!again.has(id) && (!first || first.has(id))));
  const shown = filter ? hosts.filter((h) => results.get(h.id)?.group === filter) : hosts;
  const chosen = shown.filter((h) => isOn(h.id));
  const tick = (some: TreeNode[], on: boolean) => onState({ ticks: new Map([...ticks, ...some.map((h) => [h.id, on] as const)]) });

  const byHand = !!run?.running && run.info.byHand;
  const finished = run?.rows.filter((r) => r.report).length ?? 0;
  const count = (group: ReportGroup) => hosts.filter((h) => results.get(h.id)?.group === group).length;
  const used = CONFIG_KINDS.filter((kind) => chosen.some((h) => kinds.get(h.id) === kind));

  /** Keep the list, with what came from the tree. */
  async function keep(next: Marks, enabled = list.enabled): Promise<boolean> {
    setError(null);
    try {
      await saveConfigList(enabled, next);
      onState({ draft: [] });
      return true;
    } catch (err) {
      setError(errorText(err));
      return false;
    }
  }
  const add = (id: string) => {
    const inside = new Set(hostsOf(tree, [id]));
    const next = addToList(marks, tree, id);
    const now = listed(tree, next, kinds);
    if (![...now.devices, ...now.unknown].some((h) => inside.has(h))) return setError(t("config.nothing_in_folder", { name: nodes.get(id)?.name ?? "" }));
    if (first) tick([...inside], true);
    void keep(next);
  };
  const drop = (id: string) => void keep(setChosen(marks, tree, id, false));
  async function dropAll() {
    if (!(await ask(t("config.drop_all_confirm", { n: hosts.length + unknown.length }), { title: "RustRemote", kind: "warning", okLabel: t("config.drop_all"), cancelLabel: t("common.cancel") }))) return;
    if (await keep({})) onState({ picked: [] });
  }
  const setKind = (some: TreeNode[], kind: ConfigKind) => {
    onState({ kinds: new Map([...state.kinds, ...some.map((h) => [h.id, kind] as const)]) });
    learnKinds(tree, some.map((h) => ({ id: h.id, host: h.host ?? "", kind })), configKind);
  };
  async function start() {
    const now = readable(chosen, kinds);
    setError(null);
    if (draft.length === 0 || (await keep(marks))) await backUp(tree, now);
  }
  async function setDaily(on: boolean) {
    if (!(await keep(marks, on)) || !on) return;
    // The first reading comes while somebody is here, so it may trust the keys of new devices.
    await backUp(tree, dueDevices(readable(hosts, kinds), { ...list, enabled: true, stoppedAt: null }, Date.now()));
  }

  const choicesFor = (typed: string): Choice<string>[] =>
    searchNodes(tree.nodes, typed)
      .filter((node) => (node.isFolder ? hostsOf(tree, [node.id]).some(canRun) : canRun(node)))
      .slice(0, CHOICES)
      .map((node) => {
        const inside = node.isFolder ? hostsOf(tree, [node.id]).filter((h) => canRun(h) && kinds.has(h.id)).length : 0;
        const kind = kinds.get(node.id);
        const detail = !node.isFolder ? [node.host, kind && kindTitle(kind)].filter(Boolean).join(" · ") : inside > 0 ? t("config.folder_devices", { n: inside }) : t("config.folder_none");
        return { key: node.id, label: node.name, detail, known: inList(marks, tree, node) || results.has(node.id), value: node.id };
      });

  const kindSelect = (label: string, value: string, empty: string, onChange: (kind: ConfigKind) => void) => (
    <select className={`${input} text-xs`} style={{ paddingBlock: "0.125rem" }} aria-label={label} value={value} onChange={(e) => e.target.value && onChange(e.target.value as ConfigKind)}>
      {!value && <option value="">{empty}</option>}
      {CONFIG_KINDS.map((kind) => (
        <option key={kind} value={kind}>
          {kindTitle(kind)}
        </option>
      ))}
    </select>
  );
  const kindOf = (host: TreeNode) => {
    const kind = kinds.get(host.id);
    const found = deviceKinds(tree).get(host.id);
    // What was set on the host or its folder is right and is changed there.
    if (found?.from === "set") return <span className={`truncate ${kind ? "text-slate-400" : "text-amber-400"}`} title={kind ? undefined : t("config.kind_wrong")}>{kind ? kindTitle(kind) : found.id === OTHER_KIND ? t("kind.other") : (kindInfo(found.id)?.title ?? found.id)}</span>;
    return kindSelect(t("config.kind_of", { name: host.name }), kind ?? "", t("config.choose_kind"), (next) => setKind([host], next));
  };

  const dropButton = (node: TreeNode) => {
    const label = t(node.isFolder ? "config.drop_folder" : "monitor.drop_named", { name: node.name });
    return (
      <button type="button" data-config-drop className={`${small} text-[11px] text-slate-400 hover:text-slate-200`} title={label} aria-label={label} onClick={() => drop(node.id)}>
        {t("monitor.drop")}
      </button>
    );
  };
  const deviceRow = (host: TreeNode) => {
    const plan = plans.get(host.id);
    const result = results.get(host.id) ?? null;
    const row = rows.get(host.id);
    const now = run?.running && row && row.state !== "finished" ? row.state : null;
    const why = !now && row && reason(row);
    const bad = plan?.problem ? t(PROBLEMS.has(plan.problem) ? `run.problem_${plan.problem}` : "run.problem_other") : again.has(host.id) ? t("run.repeated") : null;
    return (
      <li key={host.id} className="border-b border-slate-800/60 py-1 hover:bg-slate-800/40 [content-visibility:auto] [contain-intrinsic-size:auto_2.5rem]" data-config-row={host.name}>
        <div className={GRID}>
          <input type="checkbox" aria-label={host.name} disabled={!usable(host.id)} checked={isOn(host.id)} onChange={(e) => tick([host], e.target.checked)} />
          <span className={`h-2 w-2 rounded-full ${DOT[now === "running" ? "running" : now ? "none" : (result?.group ?? "none")]}`} />
          <span className="min-w-0">
            <span className="block truncate font-medium text-slate-200" title={host.name}>{host.name}</span>
            <span className="block truncate font-mono text-[11px] text-slate-500">
              {plan?.username && `${plan.username}@`}
              {plan?.host || host.host}
            </span>
          </span>
          {kindOf(host)}
          <span className="min-w-0">
            {now ? <span className="text-slate-400">{t(`run.state_${now}`)}</span> : <ResultText result={result} />}
            {bad && !now && <span className="block truncate text-[11px] text-amber-400" title={bad}>{bad}</span>}
          </span>
          {result?.version && !now ? (
            <button type="button" className={small} onClick={() => onShow(host.id, result.version!)}>{t(result.group === "changed" ? "config.show_diff" : "config.show")}</button>
          ) : (
            <span />
          )}
          {dropButton(host)}
        </div>
        {why && <p className="mt-1 select-text whitespace-pre-wrap pl-[3.25rem] pr-3 text-amber-300">{why}</p>}
        {why && row?.report?.answer && row.report.state !== "question" && <pre className="mx-3 mt-1 select-text overflow-x-auto rounded border border-slate-800 bg-slate-950 p-2 font-mono text-[11px] text-slate-300">{row.report.answer}</pre>}
      </li>
    );
  };
  const tickAll = (label: string, some: TreeNode[]) => {
    const can = some.filter((h) => usable(h.id));
    const on = can.filter((h) => isOn(h.id)).length;
    return (
      <input
        type="checkbox"
        aria-label={label}
        disabled={can.length === 0}
        checked={can.length > 0 && on === can.length}
        ref={(el) => {
          if (el) el.indeterminate = on > 0 && on < can.length;
        }}
        onChange={() => tick(can, on < can.length)}
      />
    );
  };
  /** Rows under a heading; `folder` can be taken out as a whole. */
  const section = (key: string, title: ReactNode, some: TreeNode[], folder?: TreeNode | null) => (
    <section key={key} data-config-section={key}>
      <h3 className="sticky top-0 z-[1] flex items-center gap-3 border-b border-slate-800 bg-slate-900 px-3 py-1 text-slate-400">
        {tickAll(typeof title === "string" ? title : key, some)}
        <span className="min-w-0 flex-1 truncate">
          {title} <span className="tabular-nums text-slate-500">{some.length}</span>
        </span>
        {folder && dropButton(folder)}
      </h3>
      <ul>{some.map(deviceRow)}</ul>
    </section>
  );
  function sections() {
    if (filter === "failed")
      return FAILURES.flatMap((problem) => {
        const some = shown.filter((h) => results.get(h.id)?.problem === problem);
        return some.length === 0 ? [] : [section(problem, <span className="whitespace-normal leading-relaxed text-amber-300">{t(`daily.problem_${problem}`)}</span>, some)];
      });
    const front = first ? shown.filter((h) => first.has(h.id)) : [];
    const rest = first ? shown.filter((h) => !first.has(h.id)) : shown;
    const folders = byFolder(tree, rest).map(({ folder, path, hosts: some }) => section(folder?.id ?? "top", folder ? path : t("config.no_folder"), some, folder));
    if (front.length === 0 || rest.length === 0) return front.length > 0 ? byFolder(tree, front).map(({ folder, path, hosts: some }) => section(folder?.id ?? "top", folder ? path : t("config.no_folder"), some, folder)) : folders;
    return [section("picked", t("config.picked"), front), ...folders];
  }

  const earlier = devices.filter((d) => d.inTree && canRun(nodes.get(d.nodeId)!));
  const today = readToday(readable(hosts, kinds), list, now);
  const lastRead = Math.max(0, ...hosts.map((h) => stored.get(h.id)?.checkedAt ?? 0));
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p className={`mr-auto max-w-xl text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t(byHand ? "config.goes_on" : "config.read_only")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          {run?.running && <button type="button" className={danger} disabled={run.stopping} onClick={stopConfigRun}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>}
          {!byHand && (
            <button type="button" data-config-go className={primary} disabled={chosen.length === 0 || wanted.length > 0} onClick={(e) => e.detail <= 1 && void start()}>
              {t("config.go", { n: chosen.length })}
            </button>
          )}
        </>
      }
    >
      {tabs}
      <AddHost name="config-add" autoFocus label={t("config.add")} none={t("config.add_none")} choicesFor={choicesFor} onAdd={add} />
      {hosts.length === 0 && unknown.length === 0 ? (
        <div className="min-h-0 flex-1 space-y-3 text-slate-400" data-config-empty>
          <p>{t("config.list_empty")}</p>
          <p className="flex flex-wrap gap-2">
            {earlier.length > 0 && <button type="button" className={plain} onClick={() => void keep(earlier.reduce((all: Marks, d) => addToList(all, tree, d.nodeId), marks))}>{t("config.add_stored", { n: earlier.length })}</button>}
            {known.size > 0 && <button type="button" className={plain} onClick={() => void keep(addToList(marks, tree, ALL))}>{t("config.add_known", { n: known.size })}</button>}
          </p>
        </div>
      ) : (
        <>
          <div className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-400">
            <label className="flex items-center gap-2 text-sm font-medium text-slate-200" title={t("daily.hint")}>
              <input type="checkbox" data-config-daily checked={list.enabled} onChange={(e) => void setDaily(e.target.checked)} />
              {t("daily.on")}
            </label>
            <span data-config-status>
              {run?.running
                ? t("config.reading", { done: finished, n: run.rows.length })
                : list.enabled
                  ? [t("daily.read_today", { done: today, n: hosts.length }), lastRead > 0 && t("config.checked_at", { when: when(lastRead) }), list.stoppedAt && daysAgo(new Date(list.stoppedAt * 1000), now) === 0 && t("daily.stopped")].filter(Boolean).join(" · ")
                  : t("daily.hint")}
            </span>
          </div>
          {run?.running && (
            <div className="h-1 shrink-0 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={finished} aria-valuemax={run.rows.length}>
              <div className="h-full bg-sky-500 transition-[width]" style={{ width: `${(100 * finished) / Math.max(1, run.rows.length)}%` }} />
            </div>
          )}
          {run?.error && !run.running && <p className="shrink-0 select-text text-xs text-red-400">{run.error}</p>}
          <div className="flex shrink-0 flex-wrap items-center gap-1.5">
            <Chip on={!filter} label={t("run.filter_all")} n={hosts.length} onClick={() => onState({ filter: null })} />
            {REPORT_GROUPS.map((group) => (
              <Chip key={group} on={filter === group} label={t(`config.group_${group}`)} n={count(group)} dot={DOT[group]} onClick={() => onState({ filter: filter === group ? null : group })} />
            ))}
          </div>
          <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800 text-xs">
            <div className={`${GRID} shrink-0 border-b border-slate-800 py-1.5 text-[11px] text-slate-500`}>
              {tickAll(t("run.filter_all"), shown)}
              <span />
              <span>{t("config.col_device")}</span>
              <span>{t("config.col_kind")}</span>
              <span>{t("config.col_result")}</span>
              <button type="button" className="col-span-2 justify-self-end rounded px-1 hover:bg-slate-800 hover:text-slate-200" onClick={() => void dropAll()}>{t("config.drop_all")}</button>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto" data-config-list>
              {!filter && unknown.length > 0 && (
                <section data-config-unknown>
                  <div className="flex items-center gap-2 border-b border-slate-800 bg-slate-900 px-3 py-1.5 text-slate-400">
                    <span className="mr-auto">{t("config.unknown", { n: unknown.length })}</span>
                    {unknownOpen && <span className="w-40">{kindSelect(t("config.kind_for_all"), "", t("config.kind_for_all"), (kind) => setKind(unknown, kind))}</span>}
                    {hosts.length > 0 && <button type="button" className={small} aria-expanded={unknownOpen} onClick={() => setShowUnknown(!showUnknown)}>{t(showUnknown ? "common.hide" : "config.unknown_show")}</button>}
                  </div>
                  {unknownOpen && (
                    <ul>
                      {unknown.map((host) => (
                        <li key={host.id} className={`${GRID} py-1 [content-visibility:auto]`}>
                          <span />
                          <span />
                          <span className="min-w-0">
                            <span className="block truncate" title={host.name}>{host.name}</span>
                            <span className="block truncate font-mono text-[11px] text-slate-500">{host.host}</span>
                          </span>
                          {kindOf(host)}
                          <span className="col-span-2" />
                          {dropButton(host)}
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
              )}
              {sections()}
              {shown.length === 0 && hosts.length > 0 && <p className="p-3 text-slate-500">{t("run.no_match")}</p>}
            </div>
          </div>
          {used.length > 0 && (
            <p className="flex shrink-0 flex-wrap gap-x-4 gap-y-1 text-xs leading-relaxed text-slate-500" data-config-commands>
              <span>{t("config.sent")}</span>
              {used.map((kind) => (
                <span key={kind}>
                  {kindTitle(kind)} <code className="whitespace-nowrap rounded bg-slate-800 px-1 text-slate-300">{CONFIG_COMMANDS[kind]}</code>
                </span>
              ))}
            </p>
          )}
        </>
      )}
    </Frame>
  );
}

function ResultText({ result }: { result: LastResult | null }) {
  if (!result) return <span className="text-slate-500">{t("config.result_none")}</span>;
  const { group, problem, at } = result;
  return (
    <>
      {problem ? (
        <span className="block truncate text-red-400" title={t(`daily.problem_${problem}`)}>{t(`config.short_${problem}`)}</span>
      ) : (
        <span className="block truncate">
          {t(`config.state_${group}`)} {group === "changed" && <Counts added={result.added} removed={result.removed} />}
        </span>
      )}
      {at && <span className="block truncate text-[11px] text-slate-500">{when(at)}</span>}
    </>
  );
}
