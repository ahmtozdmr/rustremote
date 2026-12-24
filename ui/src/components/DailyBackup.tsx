import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api, errorText, type ConfigKind, type DailyBackup as Daily, type Tree } from "../api";
import { canRun } from "../bulkRun";
import { CONFIG_COMMANDS, kindTitle, knownKinds, type DeviceHistory } from "../configBackup";
import { changesByDay, choiceRows, chosenDevices, daysAgo, dueDevices, openRows, setChosen, summary, type ChoiceRow, type DailyDevice, type DailyFailure, type Marks } from "../dailyBackup";
import { dailySeen, saveDaily, startDaily, stopDaily, useDaily, useDailyRun } from "../dailyBackupStore";
import { deviceKinds } from "../deviceKind";
import { getLang, t } from "../i18n";
import { Frame, plain, primary, quiet } from "./BulkCommand";
import { Chip, Counts, small, when } from "./deviceParts";

interface Props {
  tabs: ReactNode;
  tree: Tree;
  devices: DeviceHistory[];
  onShow: (node: string, version: string) => void;
  onClose: () => void;
}

/** Days of changes in the list. */
const DAYS = 30;
/** With more rows than this only the folders are open at first. */
const MANY = 60;

const dayName = (day: Date, now: number) => {
  const ago = daysAgo(day, now);
  return ago === 0 ? t("daily.today") : ago === 1 ? t("daily.yesterday") : day.toLocaleDateString(getLang(), { weekday: "long", day: "numeric", month: "long" });
};
const clock = (secs: number) => new Date(secs * 1000).toLocaleTimeString(getLang(), { timeStyle: "short" });

/** The configuration backup that runs once a day by itself: what it found, and what it reads. */
export default function DailyBackup({ tabs, tree, devices, onShow, onClose }: Props) {
  const daily = useDaily();
  const [read, setRead] = useState<Record<string, ConfigKind> | null>(null);
  const [choosing, setChoosing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api
      .deviceKinds()
      .then(setRead)
      .catch((err) => {
        setError(errorText(err));
        setRead({});
      });
  }, []);
  const kinds = useMemo(() => read && knownKinds(tree, tree.nodes.filter(canRun), read), [tree, read]);
  if (!daily || !kinds)
    return (
      <Frame title={t("config.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        {tabs}
        <p className={`flex-1 ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.loading")}</p>
      </Frame>
    );
  if (!daily.enabled || choosing)
    return (
      <Choice
        tabs={tabs}
        tree={tree}
        kinds={kinds}
        daily={daily}
        onClose={onClose}
        onBack={daily.enabled ? () => setChoosing(false) : null}
        onSave={async (marks) => {
          await saveDaily(true, marks);
          setChoosing(false);
          // The first reading starts while the person is here and may trust the keys of new devices.
          const now: Daily = { ...daily, enabled: true, stoppedAt: null };
          void startDaily(tree, dueDevices(chosenDevices(tree, marks, kinds), now, Date.now()), true);
        }}
      />
    );
  return <Overview tabs={tabs} tree={tree} kinds={kinds} daily={daily} devices={devices} onShow={onShow} onChoose={() => setChoosing(true)} onClose={onClose} />;
}

function Overview({ tabs, tree, kinds, daily, devices, onShow, onChoose, onClose }: Props & { kinds: ReadonlyMap<string, ConfigKind>; daily: Daily; onChoose: () => void }) {
  const run = useDailyRun();
  const [view, setView] = useState<"changes" | "problems">("changes");
  const [error, setError] = useState<string | null>(null);
  const now = Date.now();
  // What is new is seen now; it goes from the status bar.
  const news = daily.unseen.length > 0 || daily.unseenProblem;
  useEffect(() => {
    if (news) void dailySeen().catch(() => undefined);
  }, [news]);
  const nodes = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const chosen = useMemo(() => chosenDevices(tree, daily.marks, kinds), [tree, daily.marks, kinds]);
  const days = useMemo(() => changesByDay(devices, now, DAYS), [devices, new Date(now).toDateString()]); // eslint-disable-line react-hooks/exhaustive-deps
  const { total, today, lastRead, problems } = summary(chosen, daily, now);
  const details = new Map(run?.rows.map((row) => [row.id, row.report?.error]));
  const finished = run?.rows.filter((r) => r.report).length ?? 0;
  const again = (list: DailyDevice[]) => void startDaily(tree, list, true);
  const failed = new Set(problems.flatMap((p) => p.devices.map((d) => d.id)));
  const byName = (list: DailyFailure[]) => [...list].sort((a, b) => (nodes.get(a.id)?.name ?? "").localeCompare(nodes.get(b.id)?.name ?? "", undefined, { numeric: true }));
  const changed = days.reduce((sum, day) => sum + day.changes.length, 0);
  async function off() {
    try {
      await saveDaily(false, daily.marks);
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
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("daily.open_only")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          <button type="button" className={plain} onClick={onChoose}>{t("daily.choose")}</button>
          {run?.running
            ? <button type="button" className={plain} disabled={run.stopping} onClick={stopDaily}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>
            : <button type="button" className={primary} disabled={total === 0} onClick={() => again(chosen)}>{t("daily.now", { n: total })}</button>}
        </>
      }
    >
      {tabs}
      <div className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-1">
        <label className="flex items-center gap-2 font-medium">
          <input type="checkbox" checked onChange={() => void off()} />
          {t("daily.on")}
        </label>
        <span className="text-xs text-slate-400" data-daily-status>
          {run?.running
            ? t("daily.reading", { done: finished, n: run.rows.length })
            : [t("daily.read_today", { done: today, n: total }), lastRead && t("daily.last", { when: when(lastRead) }), daily.stoppedAt && daysAgo(new Date(daily.stoppedAt * 1000), now) === 0 && t("daily.stopped")].filter(Boolean).join(" · ")}
        </span>
      </div>
      {run?.running && (
        <div className="h-1 shrink-0 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={finished} aria-valuemax={run.rows.length}>
          <div className="h-full bg-sky-500 transition-[width]" style={{ width: `${(100 * finished) / Math.max(1, run.rows.length)}%` }} />
        </div>
      )}
      {run?.error && !run.running && <p className="shrink-0 select-text text-xs text-red-400">{run.error}</p>}
      <div className="flex shrink-0 items-center gap-1.5">
        <Chip on={view === "changes"} label={t("daily.changes")} n={changed} dot="bg-amber-400" onClick={() => setView("changes")} />
        <Chip on={view === "problems"} label={t("daily.problems")} n={failed.size} dot="bg-red-500" onClick={() => setView("problems")} />
        {view === "problems" && failed.size > 0 && !run?.running && (
          <button type="button" className={`ml-auto text-xs ${small}`} onClick={() => again(chosen.filter((d) => failed.has(d.id)))}>{t("daily.again", { n: failed.size })}</button>
        )}
      </div>
      {view === "changes" ? (
        <div className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-daily-changes>
          {days.length === 0 && <p className="p-3 text-slate-500">{t("daily.no_changes", { n: DAYS })}</p>}
          {days.map(({ day, changes }) => (
            <section key={day.getTime()}>
              <h3 className="sticky top-0 border-b border-slate-800 bg-slate-900 px-3 py-1 font-semibold text-slate-300">{dayName(day, now)}</h3>
              <ul>
                {changes.map(({ device, version }) => (
                  <li key={version.id} className="flex items-center gap-3 border-b border-slate-800/60 px-3 py-1.5 [content-visibility:auto]">
                    <span className="w-10 shrink-0 tabular-nums text-slate-500">{clock(version.takenAt)}</span>
                    <span className="w-48 shrink-0 truncate font-medium text-slate-200" title={device.name}>{device.name}</span>
                    <span className="w-32 shrink-0 truncate font-mono text-slate-500">{device.host}</span>
                    <span className="w-20 shrink-0"><Counts added={version.added ?? 0} removed={version.removed ?? 0} /></span>
                    <span className="min-w-0 flex-1 truncate font-mono text-slate-500" title={version.note ?? undefined}>{version.note}</span>
                    <button type="button" className={small} onClick={() => onShow(device.nodeId, version.id)}>{t("config.show_diff")}</button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-daily-problems>
          {problems.length === 0 && <p className="p-3 text-slate-500">{t("daily.no_problems")}</p>}
          {problems.map(({ problem, again, devices: list }) => (
            <section key={problem}>
              <h3 className={`sticky top-0 border-b border-slate-800 bg-slate-900 px-3 py-1.5 leading-relaxed ${again ? "text-slate-300" : "text-amber-300"}`}>{t(`daily.problem_${problem}`)}</h3>
              <ul>
                {byName(list).map(({ id, failedAt, readAt }) => {
                  const detail = details.get(id);
                  return (
                    <li key={id} className="flex items-center gap-3 border-b border-slate-800/60 px-3 py-1.5 [content-visibility:auto]" title={detail ? errorText(detail) : undefined}>
                      <span className="w-60 shrink-0 truncate font-medium text-slate-200">{nodes.get(id)?.name}</span>
                      <span className="w-40 shrink-0 truncate font-mono text-slate-500">{nodes.get(id)?.host}</span>
                      <span className="min-w-0 flex-1 truncate text-slate-500">{readAt ? t("daily.last", { when: when(readAt) }) : t("daily.never")}</span>
                      <span className="shrink-0 text-slate-500">{t("daily.tried_at", { when: when(failedAt) })}</span>
                    </li>
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
      )}
    </Frame>
  );
}

/** The folders and hosts it reads, what they are sent, and the button that switches it on. */
function Choice({ tabs, tree, kinds, daily, onSave, onBack, onClose }: { tabs: ReactNode; tree: Tree; kinds: ReadonlyMap<string, ConfigKind>; daily: Daily; onSave: (marks: Marks) => Promise<void>; onBack: (() => void) | null; onClose: () => void }) {
  const [marks, setMarks] = useState<Marks>(daily.marks);
  const [error, setError] = useState<string | null>(null);
  const rows = useMemo(() => choiceRows(tree, marks, kinds), [tree, marks, kinds]);
  const [closed, setClosed] = useState<ReadonlySet<string>>(() => {
    // The folders that hold the devices themselves.
    const parents = rows.flatMap((r) => (r.node && !r.node.isFolder && r.node.parent ? [r.node.parent] : []));
    return new Set(rows.length > MANY ? parents : []);
  });
  const chosen = useMemo(() => chosenDevices(tree, marks, kinds), [tree, marks, kinds]);
  const used = [...new Set(chosen.map((d) => d.kind))];
  const unknown = useMemo(() => tree.nodes.filter((n) => canRun(n) && !kinds.has(n.id) && !deviceKinds(tree).has(n.id)).length, [tree, kinds]);
  const row = ({ id, node, depth, count, chosen: on }: ChoiceRow) => {
    const folder = !node || node.isFolder;
    return (
      <li key={id || "all"} className="flex items-center gap-1.5 px-3 py-1 hover:bg-slate-800/60 [content-visibility:auto]" style={{ paddingLeft: `${0.75 + depth * 1.1}rem` }}>
        {node?.isFolder ? (
          <button
            type="button"
            className="w-4 shrink-0 text-slate-500 hover:text-slate-200"
            aria-expanded={!closed.has(id)}
            aria-label={t(closed.has(id) ? "daily.open_folder" : "daily.close_folder", { name: node.name })}
            onClick={() => setClosed((prev) => new Set(prev.has(id) ? [...prev].filter((x) => x !== id) : [...prev, id]))}
          >
            {closed.has(id) ? "▸" : "▾"}
          </button>
        ) : (
          node && <span className="w-4 shrink-0" />
        )}
        <label className="flex min-w-0 flex-1 items-center gap-2">
          <input
            type="checkbox"
            checked={count > 0 && on === count}
            ref={(el) => {
              if (el) el.indeterminate = on > 0 && on < count;
            }}
            onChange={() => setMarks((prev) => setChosen(prev, tree, id, on < count))}
          />
          <span className={`truncate ${folder ? "font-medium text-slate-200" : ""}`}>{node ? node.name : t("daily.all")}</span>
          {folder ? <span className="shrink-0 tabular-nums text-slate-500">{on} / {count}</span> : <span className="truncate font-mono text-slate-500">{node.host}</span>}
        </label>
        {!folder && <span className="shrink-0 text-slate-500">{kindTitle(kinds.get(id)!)}</span>}
      </li>
    );
  };
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p className={`mr-auto max-w-xl text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.read_only")}</p>
          <button type="button" className={quiet} onClick={onBack ?? onClose}>{t(onBack ? "common.back" : "common.close")}</button>
          <button type="button" data-daily-save className={primary} disabled={chosen.length === 0} onClick={(e) => e.detail <= 1 && void onSave(marks).catch((err) => setError(errorText(err)))}>
            {t(onBack ? "daily.save" : "daily.switch_on", { n: chosen.length })}
          </button>
        </>
      }
    >
      {tabs}
      <p className="shrink-0 text-xs leading-relaxed text-slate-400">{t("daily.info")}</p>
      <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 py-1 text-xs" data-daily-choice>
        {rows[0]!.count === 0 ? <li className="p-3 leading-relaxed text-slate-500">{t("config.none_known")}</li> : openRows(rows, closed).map(row)}
      </ul>
      <div className="shrink-0 space-y-1 text-xs leading-relaxed text-slate-500" data-daily-commands>
        <p>{t("daily.new_devices")}{unknown > 0 && ` ${t("daily.unknown", { n: unknown })}`}</p>
        {used.length > 0 && (
          <p className="flex flex-wrap gap-x-4 gap-y-1">
            <span>{t("config.sent")}</span>
            {used.map((kind) => (
              <span key={kind}>
                {kindTitle(kind)} <code className="whitespace-nowrap rounded bg-slate-800 px-1 text-slate-300">{CONFIG_COMMANDS[kind]}</code>
              </span>
            ))}
          </p>
        )}
      </div>
    </Frame>
  );
}
