import { useCallback, useEffect, useMemo, useState } from "react";
import { api, confirmDelete, errorText, type ComparedDevice, type ConfigKind, type DeviceAnswer, type DeviceCheck as Check, type ReadPurpose, type TopicDiff, type Tree } from "../api";
import { kindTitle } from "../configBackup";
import { CHECK_GROUPS, differs, groupOfCheck, openCheck, readAfter, STATE_COMMANDS, type CheckGroup } from "../deviceRead";
import { startReadRun, useReadRun } from "../deviceReadStore";
import { getLang, t, useLang } from "../i18n";
import { hostsOf } from "../selection";
import { Frame, plain, primary, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import DevicePlan from "./DevicePlan";
import { Chip, RawOutput, small, when } from "./deviceParts";
import { input } from "./nodeFields";
import ReadProgress from "./ReadProgress";

type View =
  | { name: "checks"; id?: string }
  | { name: "before"; ids: string[]; check: Check | null }
  | { name: "after"; ids: string[]; check: Check }
  | { name: "results" };

const PARALLEL = 5;

/** What switches and firewalls are doing before and after a change, and what is different. */
export default function DeviceCheck({ ids, results, tree, onClose }: { ids: string[]; results?: boolean; tree: Tree; onClose: () => void }) {
  useLang();
  const run = useReadRun();
  const [checks, setChecks] = useState<Check[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View | null>(results || run?.running ? { name: "results" } : null);
  const running = !!run?.running;
  const load = useCallback(
    () =>
      api
        .deviceCheckList()
        .then(setChecks)
        .catch((err) => {
          setError(errorText(err));
          setChecks([]);
        }),
    [],
  );
  // Also when a run ends: it has stored something.
  useEffect(() => void load(), [load, running]);

  const first = useMemo((): View | null => {
    if (!checks) return null;
    if (ids.length === 0) return checks.length > 0 ? { name: "checks" } : { name: "before", ids: [], check: null };
    // Who comes back after the change wants the second half.
    const open = openCheck(checks, new Set(hostsOf(tree, ids).map((h) => h.id)));
    return open ? { name: "checks", id: open.id } : { name: "before", ids, check: null };
    // Only the first answer decides where the window starts.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [!checks]);
  const shown = view ?? first;

  if (shown?.name === "results" && run)
    return (
      <ReadProgress
        run={run}
        onClose={onClose}
        onShow={() => setView({ name: "checks", id: run.info.check ?? undefined })}
        onAgain={(failed) => {
          const check = checks?.find((c) => c.id === run.info.check) ?? null;
          setView(run.info.purpose === "after" && check ? { name: "after", ids: failed, check } : { name: "before", ids: failed, check });
        }}
      />
    );
  if (!shown || !checks || shown.name === "results")
    return (
      <Frame title={t("check.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        <p className="flex-1 text-slate-500">{t("config.loading")}</p>
      </Frame>
    );
  if (shown.name === "checks")
    return (
      <Checks
        checks={checks}
        tree={tree}
        error={error}
        start={shown.id}
        onClose={onClose}
        onChanged={load}
        onNew={() => setView({ name: "before", ids, check: null })}
        onAfter={(check) => setView({ name: "after", ids: check.devices.filter((d) => d.phase === "before").map((d) => d.nodeId), check })}
      />
    );
  return (
    <Plan
      key={`${shown.name} ${shown.check?.id} ${shown.ids.join()}`}
      ids={shown.ids}
      check={shown.check}
      after={shown.name === "after"}
      tree={tree}
      onBack={checks.length > 0 ? () => setView({ name: "checks", id: shown.check?.id }) : undefined}
      onStarted={() => setView({ name: "results" })}
      onClose={onClose}
    />
  );
}

function Plan({ ids, check, after, tree, onBack, onStarted, onClose }: { ids: string[]; check: Check | null; after: boolean; tree: Tree; onBack?: () => void; onStarted: () => void; onClose: () => void }) {
  const [name, setName] = useState(() => check?.name ?? t("check.default_name", { when: new Date().toLocaleString(getLang(), { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" }) }));
  const fixed = useMemo(() => (after ? new Map<string, ConfigKind>(check?.devices.filter((d) => d.phase === "before").map((d) => [d.nodeId, d.kind])) : undefined), [after, check]);
  const gone = after ? ids.filter((id) => !tree.nodes.some((n) => n.id === id)).length : 0;
  return (
    <DevicePlan
      title={after && check ? t("check.after_title", { name: check.name }) : t("check.before_title")}
      ids={ids}
      tree={tree}
      commands={STATE_COMMANDS}
      fixed={fixed}
      note={t("check.read_only")}
      go={(n) => t(after ? "check.go_after" : "check.go_before", { n })}
      blocked={!name.trim()}
      onBack={onBack}
      onClose={onClose}
      onGo={(devices, names) => {
        const purpose: ReadPurpose = after && check ? { type: "after", check: check.id } : { type: "before", name, check: check?.id ?? null };
        void startReadRun(purpose, devices, names, PARALLEL);
        onStarted();
      }}
    >
      {!check && (
        <label className="flex shrink-0 items-center gap-3">
          <span className="shrink-0 text-slate-400">{t("check.name")}</span>
          <input className={`${input} py-1`} value={name} maxLength={200} onChange={(e) => setName(e.target.value)} data-check-name />
        </label>
      )}
      {!after && <p className="shrink-0 text-xs text-slate-400">{t("check.before_hint")}</p>}
      {gone > 0 && <p className="shrink-0 text-xs text-amber-400">{t("check.gone", { n: gone })}</p>}
    </DevicePlan>
  );
}

function Checks({ checks, tree, error, start, onClose, onChanged, onNew, onAfter }: {
  checks: Check[];
  tree: Tree;
  error: string | null;
  start?: string;
  onClose: () => void;
  onChanged: () => Promise<void>;
  onNew: () => void;
  onAfter: (check: Check) => void;
}) {
  const [id, setId] = useState(start);
  const [failed, setFailed] = useState<string | null>(null);
  const check = checks.find((c) => c.id === id) ?? checks[0];
  const known = check?.devices.some((d) => d.phase === "before" && tree.nodes.some((n) => n.id === d.nodeId));

  async function remove(one: Check) {
    if (!(await confirmDelete(t("check.delete_confirm", { name: one.name })))) return;
    try {
      await api.deviceCheckDelete(one.id);
      setId(undefined);
      await onChanged();
    } catch (err) {
      setFailed(errorText(err));
    }
  }

  const problem = error ?? failed;
  return (
    <Frame
      title={t("check.title")}
      onClose={onClose}
      footer={
        <>
          <p className={`mr-auto text-xs ${problem ? "select-text text-red-400" : "text-slate-500"}`}>{problem ?? t("check.kept")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" className={plain} onClick={onNew}>{t("check.new")}</button>
          {check && <button type="button" className={readAfter(check) ? plain : primary} disabled={!known} onClick={() => onAfter(check)}>{t(readAfter(check) ? "check.after_again" : "check.after")}</button>}
        </>
      }
    >
      <div className="flex min-h-0 flex-1 gap-3">
        <ul className="min-h-0 w-60 shrink-0 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-checks>
          {checks.map((c) => (
            <li key={c.id} className="border-b border-slate-800/60">
              <button type="button" aria-pressed={c === check} className={`w-full px-3 py-1.5 text-left ${c === check ? "bg-sky-900/40" : "hover:bg-slate-800/60"}`} onClick={() => setId(c.id)}>
                <span className="block truncate font-medium text-slate-200" title={c.name}>{c.name}</span>
                <span className="block truncate text-slate-500">{t("check.devices", { n: c.devices.filter((d) => d.phase === "before").length, when: when(c.createdAt) })}</span>
                {!readAfter(c) && <span className="block truncate text-amber-400">{t("check.waiting")}</span>}
              </button>
            </li>
          ))}
          {checks.length === 0 && <li className="p-3 leading-relaxed text-slate-500">{t("check.empty")}</li>}
        </ul>
        {check && <Comparison key={check.id} check={check} onDelete={() => void remove(check)} />}
      </div>
    </Frame>
  );
}

const DOT: Record<CheckGroup, string> = {
  worse: "bg-red-500",
  changed: "bg-amber-400",
  incomplete: "bg-slate-500",
  same: "bg-emerald-400",
};

/** What changed, as text for a mail or a ticket. */
function summary(check: Check, devices: ComparedDevice[]): string {
  const topic = (d: TopicDiff) => [
    ...d.changes.map((c) => `  ${c.worse ? "!" : "-"} ${t(`check.topic_${d.topic}`)}: ${c.key}: ${c.before ?? t("check.absent")} → ${c.after ?? t("check.absent")}`),
    ...d.gone.map((line) => `  − ${line.trim()}`),
    ...d.new.map((line) => `  + ${line.trim()}`),
    ...(d.compared === "missing" ? [`  ? ${t("check.not_compared", { commands: d.command })}`] : []),
  ];
  const device = (d: ComparedDevice) => {
    const times = `${d.before ? when(d.before) : "?"} → ${d.after ? when(d.after) : t("check.not_read_after")}`;
    return [`${d.name} (${d.host}): ${t(`check.group_${groupOfCheck(d)}`)}, ${times}`, ...(d.after ? d.topics.flatMap(topic) : [])].join("\n");
  };
  return [check.name, ...devices.map(device)].join("\n");
}

function Comparison({ check, onDelete }: { check: Check; onDelete: () => void }) {
  const [devices, setDevices] = useState<ComparedDevice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState<CheckGroup | null>(null);
  const [raw, setRaw] = useState<ComparedDevice | null>(null);
  const done = readAfter(check);
  const stamp = check.devices.map((d) => d.takenAt).join();
  useEffect(() => {
    let gone = false;
    api
      .deviceCheckCompare(check.id)
      .then((list) => !gone && setDevices(list.sort((a, b) => CHECK_GROUPS.indexOf(groupOfCheck(a)) - CHECK_GROUPS.indexOf(groupOfCheck(b)) || a.name.localeCompare(b.name, undefined, { numeric: true }))))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [check.id, stamp]);
  const count = (group: CheckGroup) => devices?.filter((d) => groupOfCheck(d) === group).length ?? 0;
  const shown = devices?.filter((d) => !filter || groupOfCheck(d) === filter) ?? [];
  if (raw) return <Outputs check={check} device={raw} onBack={() => setRaw(null)} />;
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2 text-xs" data-check>
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-sm font-semibold" title={check.name}>{check.name}</span>
        {done && devices && <CopyButton text={summary(check, devices)} />}
        <button type="button" className={`${small} text-red-400`} onClick={onDelete}>{t("common.delete")}</button>
      </div>
      {error && <p className="select-text text-red-400">{error}</p>}
      {!devices && !error && <p className="text-slate-500">{t("config.loading")}</p>}
      {devices && !done && <p className="leading-relaxed text-slate-300">{t("check.now_change")}</p>}
      {devices && done && (
        <div className="flex flex-wrap items-center gap-1.5">
          <Chip on={!filter} label={t("run.filter_all")} n={devices.length} onClick={() => setFilter(null)} />
          {CHECK_GROUPS.map((group) => (
            <Chip key={group} on={filter === group} label={t(`check.group_${group}`)} n={count(group)} dot={DOT[group]} onClick={() => setFilter(filter === group ? null : group)} />
          ))}
        </div>
      )}
      {devices && (
        <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800" data-check-devices>
          {shown.map((device) => (
            <li key={device.nodeId} className="border-b border-slate-800/60 px-3 py-2">
              <div className="flex items-center gap-2">
                <span className={`h-2 w-2 shrink-0 rounded-full ${done ? DOT[groupOfCheck(device)] : "bg-slate-700"}`} />
                <span className="truncate font-medium text-slate-200">{device.name}</span>
                <span className="truncate font-mono text-slate-500">{device.host}</span>
                <span className="shrink-0 text-slate-500">{kindTitle(device.kind)}</span>
                <span className="ml-auto shrink-0 text-slate-500">
                  {device.before ? when(device.before) : "?"}
                  {done && <> → {device.after ? when(device.after) : <span className="text-amber-400">{t("check.not_read_after")}</span>}</>}
                </span>
                <button type="button" className={small} onClick={() => setRaw(device)}>{t("read.output")}</button>
              </div>
              {done && device.after !== null && <Changes device={device} />}
              {!done && <NothingRead topics={device.topics.filter((d) => d.rows[0] === 0)} />}
            </li>
          ))}
          {shown.length === 0 && <li className="p-3 text-slate-500">{t("run.no_match")}</li>}
        </ul>
      )}
    </div>
  );
}

/** Before the change: which topics have nothing to compare later. */
function NothingRead({ topics }: { topics: TopicDiff[] }) {
  if (topics.length === 0) return null;
  return <p className="mt-1 pl-4 text-slate-500">{t("check.nothing_read", { topics: [...new Set(topics.map((d) => t(`check.topic_${d.topic}`)))].join(", ") })}</p>;
}

function Changes({ device }: { device: ComparedDevice }) {
  const changed = device.topics.filter(differs);
  const missing = device.topics.filter((d) => d.compared === "missing");
  if (changed.length + missing.length === 0) return null;
  return (
    <div className="mt-1.5 space-y-1.5 pl-4">
      {changed.map((d) => (
        <div key={d.command}>
          <p className="text-slate-400">{t(`check.topic_${d.topic}`)}</p>
          {d.changes.length > 0 && (
            <table className="w-full table-fixed">
              <tbody>
                {d.changes.map((c) => (
                  <tr key={c.key} className={c.worse ? "text-red-300" : "text-slate-300"} data-worse={c.worse || undefined}>
                    <td className="w-2/5 select-text break-words py-0.5 pr-2 align-top font-mono">{c.key}</td>
                    <td className="select-text break-words py-0.5 align-top font-mono">
                      {c.before ?? <span className="text-slate-500">{t("check.absent")}</span>} → {c.after ?? <span className="text-slate-500">{t("check.absent")}</span>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {d.gone.length + d.new.length > 0 && (
            <div className="mt-0.5 overflow-x-auto rounded border border-slate-800 bg-slate-950 p-2 font-mono text-[11px]">
              <p className="mb-1 font-sans text-slate-500">{t("check.unread")}</p>
              {d.gone.map((line, n) => <p key={`-${n}`} className="select-text whitespace-pre text-red-300">− {line}</p>)}
              {d.new.map((line, n) => <p key={`+${n}`} className="select-text whitespace-pre text-emerald-300">+ {line}</p>)}
            </div>
          )}
        </div>
      ))}
      {missing.length > 0 && <p className="text-amber-400">{t("check.not_compared", { commands: missing.map((d) => d.command).join(", ") })}</p>}
    </div>
  );
}

function Outputs({ check, device, onBack }: { check: Check; device: ComparedDevice; onBack: () => void }) {
  const [phase, setPhase] = useState<"before" | "after">("before");
  const [output, setOutput] = useState<{ before: DeviceAnswer[]; after: DeviceAnswer[] } | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.deviceCheckOutput(check.id, device.nodeId).then(setOutput).catch((err) => setError(errorText(err)));
  }, [check.id, device.nodeId]);
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2 text-xs">
      <div className="flex items-center gap-2">
        <button type="button" className={small} onClick={onBack}>← {t("common.back")}</button>
        <span className="truncate text-sm font-semibold">{device.name}</span>
        {output && output.after.length > 0 && (
          <span className="ml-auto flex overflow-hidden rounded-md border border-slate-700">
            {(["before", "after"] as const).map((one) => (
              <button key={one} type="button" aria-pressed={phase === one} className={`px-2 py-1 ${phase === one ? "bg-sky-900/60 text-sky-200" : "hover:bg-slate-800"}`} onClick={() => setPhase(one)}>
                {t(`check.${one}_short`)}
              </button>
            ))}
          </span>
        )}
      </div>
      {error && <p className="select-text text-red-400">{error}</p>}
      {output ? <RawOutput key={phase} answers={output[phase]} /> : !error && <p className="text-slate-500">{t("config.loading")}</p>}
    </div>
  );
}
