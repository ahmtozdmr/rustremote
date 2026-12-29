import { useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorText, type CommandLibrary, type ConfirmedHost, type PlannedHost, type RunMode, type SavedCommand, type SmartFolder, type Tree, type TreeNode } from "../api";
import { canRun, looksLikeDevice, modeFor, outcomeOf, repeated, sameOutput, shortText, toCsv, type Outcome } from "../bulkRun";
import { clearBulkRun, continueBulkRun, dropHeld, startBulkRun, stopBulkRun, useBulkRun, type BulkRun, type RunOptions, type RunRow } from "../bulkRunStore";
import { readyCommands } from "../commandPacks";
import { commandParams, commandSections, copyText, DEVICE_KINDS, fillCommand, hasShellCharacters, listText, missingParams, riskyPart, type CommandValues } from "../commands";
import { deviceKinds } from "../deviceKind";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { packShown, type PackChoices } from "../packs";
import { hostsOf } from "../selection";
import { smartHosts } from "../smartFolder";
import Movable from "./Movable";
import CopyButton from "./CopyButton";
import { input } from "./nodeFields";

/** What the window starts with. */
export interface BulkCommandStart {
  /** Selected rows; folders stand for the hosts in them. */
  ids: string[];
  /** From the command vault. */
  command?: { text: string; values: CommandValues; risky: boolean };
  /** Show the run that is there instead of the form. */
  results?: boolean;
}

interface Props {
  start: BulkCommandStart;
  tree: Tree;
  library: CommandLibrary;
  /** Ready-made packs that are switched on or off. */
  packChoices: PackChoices;
  smart: SmartFolder[];
  onClose: () => void;
}

const PARALLEL = [1, 5, 10, 20];
const TIMEOUTS = [30, 60, 300, 1800];
const MODES: RunMode[] = ["auto", "exec", "shell"];
/** The button that sends appears where the one before it was: a fast second click must not hit it. */
const ARM_MS = 800;

export const plain = "shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-40";
export const quiet = "shrink-0 rounded-md px-3 py-1.5 hover:bg-slate-800";
export const primary = "shrink-0 rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40";
export const danger = "shrink-0 rounded-md bg-red-700 px-4 py-1.5 font-medium text-white hover:bg-red-600 disabled:opacity-40";

interface Form {
  text: string;
  values: CommandValues;
  /** The command was marked as risky in the vault. */
  marked: boolean;
  /** Null = the selected rows. */
  rule: string | null;
  mode: RunMode;
  parallel: number;
  timeoutSecs: number;
}

interface Planned extends PlannedHost {
  name: string;
  command: string;
  shown: string;
  mode: RunMode;
  repeated: boolean;
}

/** A large window, also used by the backup of device configurations. */
export function Frame({ title, side, onClose, children, footer }: { title: string; side?: ReactNode; onClose: () => void; children: ReactNode; footer: ReactNode }) {
  useLayer(ESC.dialog, onClose);
  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={title} data-bulk-command className="flex h-[86vh] w-[min(64rem,94vw)] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="flex items-center gap-3">
          <h2 className="min-w-0 flex-1 truncate text-base font-semibold">{title}</h2>
          {side}
        </div>
        {children}
        <div className="flex flex-wrap items-center justify-end gap-2">{footer}</div>
      </Movable>
    </div>
  );
}

/** Choose a command and hosts, confirm the list, watch the results. */
export default function BulkCommand({ start, tree, library, packChoices, smart, onClose }: Props) {
  useLang();
  const run = useBulkRun();
  const [view, setView] = useState<"form" | "review" | "results">(start.results || run?.running || run?.held ? "results" : "form");
  const [ids, setIds] = useState(start.ids);
  const [form, setForm] = useState<Form>(() => ({
    text: start.command?.text ?? "",
    values: start.command?.values ?? {},
    marked: start.command?.risky ?? false,
    rule: start.ids.length > 0 ? null : "",
    mode: "auto",
    parallel: 5,
    timeoutSecs: 60,
  }));
  const [plan, setPlan] = useState<Planned[]>([]);

  if (view === "results" && run)
    return (
      <Results
        run={run}
        onClose={onClose}
        onAgain={(rows) => {
          setIds(rows.map((r) => r.id));
          setForm((f) => ({ ...f, text: run.template, values: run.values, marked: run.marked, rule: rows.length > 0 ? null : f.rule }));
          setView("form");
        }}
        onClear={() => {
          clearBulkRun();
          onClose();
        }}
      />
    );
  if (view === "review")
    return (
      <Review
        plan={plan}
        form={form}
        onBack={() => setView("form")}
        onClose={onClose}
        onRun={(hosts, options) => {
          const params = commandParams(form.text);
          startBulkRun(
            hosts.map(({ id, host, port, username, command, mode }): ConfirmedHost => ({ id, host, port, username, command, mode })),
            hosts.map(({ id, name, host, port, username }): RunRow => ({ id, name, host, port, username, state: "waiting", result: null })),
            {
              shown: hosts.length === 1 ? hosts[0]!.shown : fillCommand(form.text, form.values, true),
              template: form.text,
              marked: form.marked,
              values: Object.fromEntries(params.filter((p) => !p.secret && form.values[p.name] !== undefined).map((p) => [p.name, form.values[p.name]!])),
            },
            options,
          );
          // Typed secrets are not kept for a second time.
          setForm((f) => ({ ...f, values: Object.fromEntries(Object.entries(f.values).filter(([name]) => !params.some((p) => p.secret && p.name === name))) }));
          setPlan([]);
          setView("results");
        }}
      />
    );
  return (
    <Compose
      form={form}
      setForm={setForm}
      ids={ids}
      tree={tree}
      library={library}
      packChoices={packChoices}
      smart={smart}
      hasResults={!!run}
      onResults={() => setView("results")}
      onClose={onClose}
      onReview={(next) => {
        setPlan(next);
        setView("review");
      }}
    />
  );
}

const duration = (secs: number) => (secs < 60 ? t("run.seconds", { n: secs }) : t("run.minutes", { n: secs / 60 }));

interface ChooserProps {
  library: CommandLibrary;
  packChoices: PackChoices;
  /** Device types of the chosen hosts. */
  kinds: ReadonlySet<string>;
  /** Text of the command that will be sent. */
  chosen: string;
  onChoose: (command: SavedCommand) => void;
}

/** The saved and the ready-made commands; a click takes one over. */
function Chooser({ library, packChoices, kinds, chosen, onChoose }: ChooserProps) {
  const lang = useLang();
  const [query, setQuery] = useState("");
  /** Opened or closed by hand; the others follow the hosts. */
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const parts = useMemo(() => {
    const kindOf = (group: string) => DEVICE_KINDS.find((k) => k.title === group)?.id ?? "-";
    const sections = (commands: SavedCommand[]) => commandSections(commands, [], "", query, (group) => kinds.has(kindOf(group)));
    const ready = DEVICE_KINDS.filter((k) => packShown(packChoices, k, kinds.has(k.id))).flatMap((k) => readyCommands(k.id));
    return [
      { title: "command.own", sections: sections(library.commands) },
      { title: "command.packs", sections: sections(ready) },
    ].filter((p) => p.sections.length > 0);
  }, [library, packChoices, kinds, query, lang]);
  return (
    <div className="flex min-h-40 flex-1 flex-col gap-1">
      <label className="shrink-0 space-y-1">
        <span className="text-slate-400">{t("run.choose")}</span>
        <input className={input} type="search" placeholder={t("run.choose_search")} value={query} onChange={(e) => setQuery(e.target.value)} />
      </label>
      <div data-chooser className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs">
        {parts.length === 0 && <p className="px-3 py-2 text-slate-500">{t("command.no_match")}</p>}
        {parts.map(({ title, sections }) => (
          <section key={title}>
            <h3 className="px-3 pb-1 pt-2 text-[11px] font-semibold uppercase tracking-wide text-slate-300">{t(title)}</h3>
            {sections.map(({ group, fits, commands }) => {
              const key = `${title}/${group}`;
              const open = query.trim() ? true : (folded[key] ?? fits);
              return (
                <div key={key}>
                  <button type="button" aria-expanded={open} className="flex w-full items-center gap-1.5 px-2 py-1 text-left hover:bg-slate-800/60" onClick={() => setFolded((f) => ({ ...f, [key]: !open }))}>
                    <span className="w-2.5 shrink-0 text-[10px] text-slate-500">{open ? "▼" : "▶"}</span>
                    <span className="truncate font-medium">{group || t("command.no_group")}</span>
                    <span className="tabular-nums text-slate-500">{commands.length}</span>
                    {fits && <span className="shrink-0 rounded bg-emerald-900/70 px-1 text-[10px] text-emerald-300">{t("run.fits")}</span>}
                  </button>
                  {open &&
                    commands.map((c) => (
                      <div key={c.id} className={`flex items-center pr-4 hover:bg-slate-800 ${c.command === chosen ? "bg-slate-800/70" : ""}`}>
                        <button type="button" data-choose aria-pressed={c.command === chosen} title={c.command} className="min-w-0 flex-1 py-1 pl-6 pr-1 text-left" onClick={() => onChoose(c)}>
                          <span className="block truncate">
                            {c.name}
                            {(c.risky || riskyPart(c.command)) && <span className="text-amber-400"> ⚠</span>}
                          </span>
                          <code className="block truncate text-[11px] text-slate-500">{listText(c.command)}</code>
                        </button>
                        <CopyButton text={copyText(c.command, null)} onMissing={() => onChoose(c)} />
                      </div>
                    ))}
                </div>
              );
            })}
          </section>
        ))}
      </div>
    </div>
  );
}

function Compose({ form, setForm, ids, tree, library, packChoices, smart, hasResults, onResults, onClose, onReview }: {
  form: Form;
  setForm: (change: (form: Form) => Form) => void;
  ids: string[];
  tree: Tree;
  library: CommandLibrary;
  packChoices: PackChoices;
  smart: SmartFolder[];
  hasResults: boolean;
  onResults: () => void;
  onClose: () => void;
  onReview: (plan: Planned[]) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const patch = (change: Partial<Form>) => setForm((f) => ({ ...f, ...change }));
  const rule = useDeferredValue(form.rule);
  const found = useMemo(() => (rule === null ? hostsOf(tree, ids) : (smartHosts(tree, [rule])[0] ?? [])), [tree, ids, rule]);
  const hosts = useMemo(() => found.filter(canRun), [found]);
  // `host`, `user` and `port` come from each host; the others are typed once.
  const params = useMemo(() => commandParams(form.text).filter((p) => !p.from), [form.text]);
  const values: CommandValues = Object.fromEntries(params.map((p) => [p.name, form.values[p.name] ?? p.fallback ?? ""]));
  const missing = missingParams(form.text, values).filter((name) => params.some((p) => p.name === name));
  const ready = !!form.text.trim() && hosts.length > 0 && missing.length === 0 && rule === form.rule;

  /** Kinds of the chosen hosts: their commands come first. */
  const kinds = useMemo(() => {
    const known = deviceKinds(tree);
    return new Set(hosts.map((h) => known.get(h.id)?.id ?? ""));
  }, [tree, hosts]);
  const copy = form.text.trim() ? copyText(form.text, null, values) : null;

  async function review() {
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      const planned = await api.bulkRunPlan(hosts.map((h) => h.id));
      const nodes = new Map<string, TreeNode>(hosts.map((h) => [h.id, h]));
      const devices = looksLikeDevice(tree, hosts);
      const again = repeated(planned.filter((p) => !p.problem));
      onReview(
        planned.map((p): Planned => {
          const node = nodes.get(p.id);
          const own = Object.fromEntries(
            commandParams(form.text).map((q) => [q.name, q.from ? { host: p.host || (node?.host ?? ""), user: p.username, port: String(p.port) }[q.from] : (values[q.name] ?? "")]),
          );
          return {
            ...p,
            name: node?.name ?? "",
            host: p.host || (node?.host ?? ""),
            command: fillCommand(form.text, own),
            shown: fillCommand(form.text, own, true),
            mode: modeFor(form.mode, devices.has(p.id)),
            repeated: again.has(p.id),
          };
        }),
      );
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  const label = "block space-y-1";
  const caption = "text-slate-400";
  return (
    <Frame
      title={t("run.title")}
      onClose={onClose}
      side={
        hasResults && (
          <button type="button" className={plain} onClick={onResults}>
            {t("run.last_results")}
          </button>
        )
      }
      footer={
        <>
          {error && <p className="mr-auto select-text text-red-400">{error}</p>}
          {!error && <p className="mr-auto text-xs text-slate-500">{t("run.nothing_yet")}</p>}
          <button type="button" className={quiet} onClick={onClose}>
            {t("common.cancel_btn")}
          </button>
          <button type="button" className={primary} disabled={!ready || busy} onClick={() => void review()}>
            {t("run.review", { n: hosts.length })}
          </button>
        </>
      }
    >
      <div className="grid min-h-0 flex-1 gap-5 md:grid-cols-2">
        <div className="flex min-h-0 flex-col gap-3 overflow-y-auto pr-1">
          <Chooser library={library} packChoices={packChoices} kinds={kinds} chosen={form.text} onChoose={(c) => patch({ text: c.command, values: {}, marked: c.risky })} />
          <div className="shrink-0 space-y-1">
            <div className="flex h-6 items-center justify-between">
              <label htmlFor="run-text" className={caption}>
                {t("run.text")}
              </label>
              {copy !== null && <CopyButton text={copy} label={t("common.copy")} />}
            </div>
            <textarea
              id="run-text"
              className={`${input} h-20 resize-y font-mono text-xs`}
              value={form.text}
              spellCheck={false}
              autoFocus={!form.text}
              placeholder={"uptime\nshow version"}
              onChange={(e) => patch({ text: e.target.value, marked: form.marked && !!e.target.value.trim() })}
            />
          </div>
          {params.map((p) => (
            <label key={p.name} className="flex items-center gap-2">
              <span className={`w-28 shrink-0 truncate ${caption}`}>{p.name}</span>
              <input
                name={p.name}
                className={input}
                type={p.secret ? "password" : "text"}
                autoComplete="off"
                spellCheck={false}
                value={values[p.name]}
                onChange={(e) => {
                  const value = e.target.value;
                  setForm((f) => ({ ...f, values: { ...f.values, [p.name]: value } }));
                }}
              />
            </label>
          ))}
          {hasShellCharacters(values) && <p className="text-xs text-amber-400">{t("command.shell_hint")}</p>}
          <details className="shrink-0">
            <summary className="cursor-pointer text-xs text-slate-400 hover:text-slate-200">{t("run.options", { n: form.parallel, time: duration(form.timeoutSecs) })}</summary>
            <div className="mt-2 grid grid-cols-3 gap-3">
              <label className={label}>
                <span className={caption}>{t("run.parallel")}</span>
                <select className={input} value={form.parallel} onChange={(e) => patch({ parallel: Number(e.target.value) })}>
                  {PARALLEL.map((n) => (
                    <option key={n} value={n}>
                      {t("bulk.hosts", { n })}
                    </option>
                  ))}
                </select>
              </label>
              <label className={label}>
                <span className={caption}>{t("run.timeout")}</span>
                <select className={input} value={form.timeoutSecs} onChange={(e) => patch({ timeoutSecs: Number(e.target.value) })}>
                  {TIMEOUTS.map((n) => (
                    <option key={n} value={n}>
                      {duration(n)}
                    </option>
                  ))}
                </select>
              </label>
              <label className={label}>
                <span className={caption}>{t("run.mode")}</span>
                <select className={input} value={form.mode} onChange={(e) => patch({ mode: e.target.value as RunMode })}>
                  {MODES.map((mode) => (
                    <option key={mode} value={mode}>
                      {t(`run.mode_${mode}`)}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <p className="mt-2 text-xs leading-relaxed text-slate-500">{t("run.mode_hint")}</p>
          </details>
        </div>

        <div className="flex min-h-0 flex-col gap-3">
          <label className={label}>
            <span className={caption}>{t("run.hosts_by_rule")}</span>
            <input
              className={`${input} font-mono`}
              value={form.rule ?? ""}
              placeholder={form.rule === null ? t("run.selection", { n: found.length }) : "#proxmox + 10.20.*"}
              spellCheck={false}
              onChange={(e) => patch({ rule: e.target.value || ids.length === 0 ? e.target.value : null })}
            />
          </label>
          {smart.length > 0 && (
            <div className="flex max-h-16 flex-wrap gap-1.5 overflow-y-auto">
              {smart.map((folder) => (
                <button
                  key={folder.id}
                  type="button"
                  aria-pressed={form.rule === folder.query}
                  title={folder.query}
                  className={`max-w-48 truncate rounded-full border px-2 py-0.5 text-xs ${form.rule === folder.query ? "border-sky-500 bg-sky-900/60 text-sky-200" : "border-slate-700 text-slate-300 hover:border-slate-500"}`}
                  onClick={() => patch({ rule: form.rule === folder.query ? (ids.length > 0 ? null : "") : folder.query })}
                >
                  {folder.name}
                </button>
              ))}
            </div>
          )}
          <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800">
            <p role="status" className="border-b border-slate-800 px-3 py-1.5 text-xs text-slate-400">
              {t("run.found", { n: hosts.length })}
              {found.length > hosts.length && <span className="block text-slate-500">{t("run.not_ssh", { n: found.length - hosts.length })}</span>}
            </p>
            <ul className="min-h-0 flex-1 overflow-y-auto px-3 py-1.5 text-xs">
              {hosts.map((host) => (
                <li key={host.id} className="flex items-center gap-2 py-0.5 [content-visibility:auto]">
                  <span className="truncate">{host.name}</span>
                  <span className="ml-auto shrink-0 font-mono text-slate-500">{host.host}</span>
                </li>
              ))}
              {hosts.length === 0 && <li className="py-2 text-slate-500">{t("run.no_hosts")}</li>}
            </ul>
          </div>
        </div>
      </div>
    </Frame>
  );
}

/** The last look before anything is sent. */
function Review({ plan, form, onBack, onClose, onRun }: { plan: Planned[]; form: Form; onBack: () => void; onClose: () => void; onRun: (hosts: Planned[], options: RunOptions) => void }) {
  const [off, setOff] = useState<ReadonlySet<string>>(() => new Set(plan.filter((p) => p.repeated).map((p) => p.id)));
  const chosen = plan.filter((p) => !p.problem && !off.has(p.id));
  const risk = useMemo(() => {
    for (const p of chosen) {
      const part = riskyPart(p.command);
      if (part) return part;
    }
    return null;
  }, [plan, off]);
  const risky = !!risk || form.marked;
  const [firstOnly, setFirstOnly] = useState(risky);
  const [typed, setTyped] = useState("");
  const [armed, setArmed] = useState(false);
  const back = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    // Enter must not send anything.
    back.current?.focus();
    const timer = window.setTimeout(() => setArmed(true), ARM_MS);
    return () => window.clearTimeout(timer);
  }, []);
  const differs = new Set(plan.map((p) => p.shown)).size > 1;
  const blocked = plan.filter((p) => p.problem).length;
  const usable = plan.length - blocked;
  const ok = armed && chosen.length > 0 && (!risky || typed.trim() === String(chosen.length));
  const toggle = (id: string) =>
    setOff((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  return (
    <Frame
      title={t("run.review_title")}
      onClose={onClose}
      footer={
        <>
          {risky && (
            <label className="mr-auto flex items-center gap-2 whitespace-nowrap text-xs text-red-300">
              {t("run.type_count", { n: chosen.length })}
              <input className={input} style={{ width: "5rem" }} inputMode="numeric" aria-label={t("run.count")} value={typed} onChange={(e) => setTyped(e.target.value)} />
            </label>
          )}
          <button ref={back} type="button" className={quiet} onClick={onBack}>
            {t("common.back")}
          </button>
          <button
            type="button"
            data-run
            className={risky ? danger : primary}
            disabled={!ok}
            onClick={(e) => e.detail <= 1 && onRun(chosen, { parallel: form.parallel, timeoutSecs: form.timeoutSecs, firstOnly })}
          >
            {risky && "⚠ "}
            {firstOnly && chosen.length > 1 ? t("run.go_first") : t("run.go", { n: chosen.length })}
          </button>
        </>
      }
    >
      {!differs && (
        <pre className="max-h-32 shrink-0 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-slate-800 bg-slate-950 p-2 font-mono text-xs text-slate-200">{plan[0]?.shown}</pre>
      )}
      {risky && (
        <p role="alert" className="shrink-0 rounded-md border border-red-500/60 bg-red-950/60 px-3 py-2 text-xs">
          {t("run.risky", { n: chosen.length })}
          {risk && (
            <>
              {" "}
              {t("command.risky_part")} <code className="rounded bg-black/40 px-1 text-red-300">{risk}</code>
            </>
          )}
        </p>
      )}
      <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800">
        <div className="flex shrink-0 items-center gap-2 border-b border-slate-800 px-3 py-1.5 text-xs text-slate-400">
          <input
            type="checkbox"
            aria-label={t("run.all")}
            checked={usable > 0 && chosen.length === usable}
            onChange={(e) => setOff(e.target.checked ? new Set() : new Set(plan.map((p) => p.id)))}
          />
          <span role="status" className="font-semibold text-slate-200">{t("run.chosen", { n: chosen.length })}</span>
          {blocked > 0 && <span className="text-amber-400">{t("run.blocked", { n: blocked })}</span>}
        </div>
        <ul className="min-h-0 flex-1 overflow-y-auto py-1 text-xs" data-plan>
          {plan.map((p) => (
            <li key={p.id} className="[content-visibility:auto]">
              <label className={`flex items-center gap-2 px-3 py-1 ${p.problem ? "opacity-70" : "cursor-pointer hover:bg-slate-800/60"}`}>
                <input type="checkbox" disabled={!!p.problem} checked={!p.problem && !off.has(p.id)} onChange={() => toggle(p.id)} />
                <span className="w-48 shrink-0 truncate" title={p.name}>{p.name}</span>
                <span className="w-56 shrink-0 truncate font-mono text-slate-400">
                  {p.username && `${p.username}@`}
                  {p.host}
                  {p.port !== 22 && p.port > 0 && `:${p.port}`}
                </span>
                {p.problem ? (
                  <span className="truncate text-amber-400">{t(PROBLEMS.has(p.problem) ? `run.problem_${p.problem}` : "run.problem_other")}</span>
                ) : (
                  <>
                    {p.mode === "shell" && <span className="shrink-0 rounded bg-slate-700/60 px-1 text-[10px]" title={t("run.device_hint")}>{t("run.device")}</span>}
                    {p.repeated && <span className="shrink-0 text-amber-400">{t("run.repeated")}</span>}
                    {differs && <code className="truncate text-slate-300" title={p.shown}>{p.shown.split("\n").join(" ⏎ ")}</code>}
                  </>
                )}
              </label>
            </li>
          ))}
        </ul>
      </div>
      <label className="flex shrink-0 items-center gap-2 text-xs">
        <input type="checkbox" checked={firstOnly} onChange={(e) => setFirstOnly(e.target.checked)} />
        {t("run.first_only")}
      </label>
    </Frame>
  );
}

/** Codes of a missing login; the rest is rare. */
export const PROBLEMS = new Set(["password_required", "username_required", "login_required", "device_choice"]);

type Shown = Outcome | "waiting" | "running";
const shownOf = (row: RunRow): Shown => (row.result ? outcomeOf(row.result) : row.state === "running" ? "running" : "waiting");

const DOT: Record<Shown, string> = {
  ok: "bg-emerald-400",
  failed: "bg-red-500",
  unsure: "bg-amber-400",
  none: "bg-slate-500",
  running: "animate-pulse bg-sky-400",
  waiting: "bg-slate-700",
};
const TEXT: Record<Shown, string> = {
  ok: "text-emerald-400",
  failed: "text-red-400",
  unsure: "text-amber-400",
  none: "text-slate-400",
  running: "text-sky-400",
  waiting: "text-slate-500",
};

/** Status of a row in words. */
function statusText(row: RunRow): string {
  const { result } = row;
  if (!result) return t(row.state === "running" ? "run.state_running" : "run.state_waiting");
  if (result.state === "done") return outcomeOf(result) === "ok" ? t("run.state_ok") : result.code !== null ? t("run.state_code", { n: result.code }) : t("run.state_refused");
  return t(`run.state_${result.state}`);
}

/** Why there is no result, or what to know about it. */
function details(row: RunRow): string | null {
  const { result } = row;
  if (!result) return null;
  if (result.error) return errorText(result.error);
  if (result.question) return t("run.question", { text: result.question });
  if (result.state === "timeout" || result.state === "stopped" || result.state === "closed") return t("run.may_run");
  if (result.state === "no_prompt") return t("run.no_prompt");
  if (result.code === 127) return t("run.not_found");
  return null;
}

const seconds = (ms: number) => (ms / 1000).toFixed(1);
const RANK: Record<Shown, number> = { failed: 0, unsure: 1, none: 2, running: 3, waiting: 4, ok: 5 };
const FILTERS: Outcome[] = ["ok", "failed", "unsure", "none"];

function Results({ run, onClose, onAgain, onClear }: { run: BulkRun; onClose: () => void; onAgain: (rows: RunRow[]) => void; onClear: () => void }) {
  const [filter, setFilter] = useState<Outcome | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<"list" | "name" | "status" | "time">("list");
  const [grouped, setGrouped] = useState(false);
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const { rows } = run;
  const finished = rows.filter((r) => r.result).length;
  const count = (outcome: Outcome) => rows.filter((r) => r.result && outcomeOf(r.result) === outcome).length;
  const trouble = rows.filter((r) => r.result && outcomeOf(r.result) !== "ok");

  const shown = useMemo(() => {
    const wanted = query.trim().toLowerCase();
    const list = rows.filter((r) => (!filter || (r.result && outcomeOf(r.result) === filter)) && (!wanted || `${r.name}\n${r.host}\n${r.result?.text ?? ""}`.toLowerCase().includes(wanted)));
    if (sort === "name") list.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    if (sort === "status") list.sort((a, b) => RANK[shownOf(a)] - RANK[shownOf(b)]);
    if (sort === "time") list.sort((a, b) => (b.result?.ms ?? 0) - (a.result?.ms ?? 0));
    return list;
  }, [rows, filter, query, sort]);
  const groups = useMemo(() => (grouped ? sameOutput(shown) : []), [grouped, shown]);

  async function saveCsv() {
    setNote(null);
    try {
      const path = await save({ defaultPath: t("run.file_name"), filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!path) return;
      const head = ["name", "address", "port", "username", "result", "exit_code", "seconds", "output"];
      const lines = shown.map((r) => [
        r.name,
        r.host,
        String(r.port),
        r.username,
        statusText(r),
        r.result?.code?.toString() ?? "",
        r.result ? seconds(r.result.ms) : "",
        [details(r), r.result?.text].filter(Boolean).join("\n"),
      ]);
      await api.bulkRunSave(path, toCsv([head, ...lines]));
      setNote({ ok: true, text: t("run.saved", { path }) });
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  const toggle = (id: string) =>
    setOpen((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const head = (key: "name" | "status" | "time", label: string, width: string) => (
    <button type="button" className={`${width} shrink-0 text-left hover:text-slate-200 ${sort === key ? "text-sky-400" : ""}`} aria-pressed={sort === key} onClick={() => setSort(sort === key ? "list" : key)}>
      {label}
      {sort === key && " ▾"}
    </button>
  );
  const chip = "rounded-full border px-2 py-0.5 text-xs";
  return (
    <Frame
      title={run.running ? t("run.running_title", { done: finished, n: rows.length }) : t("run.results_title", { n: rows.length })}
      onClose={onClose}
      side={
        run.running && (
          <button type="button" className={danger} disabled={run.stopping} onClick={stopBulkRun}>
            {t(run.stopping ? "run.stopping" : "run.stop")}
          </button>
        )
      }
      footer={
        <>
          {note && <p role="status" className={`mr-auto min-w-0 select-text truncate text-xs ${note.ok ? "text-slate-400" : "text-red-400"}`}>{note.text}</p>}
          {!run.running && !run.held && (
            <>
              <button type="button" className={quiet} onClick={onClear}>{t("run.clear")}</button>
              <button type="button" className={plain} disabled={shown.length === 0} onClick={() => void saveCsv()}>{t("run.save")}</button>
              {trouble.length > 0 && trouble.length < rows.length && (
                <button type="button" className={plain} title={t("run.again_hint")} onClick={() => onAgain(trouble)}>{t("run.again", { n: trouble.length })}</button>
              )}
              <button type="button" className={plain} title={t("run.again_hint")} onClick={() => onAgain(rows)}>{t("run.new")}</button>
            </>
          )}
          <button type="button" className={run.running ? plain : primary} onClick={onClose}>{t(run.running ? "run.background" : "common.close")}</button>
        </>
      }
    >
      <pre className="max-h-16 shrink-0 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-slate-800 bg-slate-950 px-2 py-1 font-mono text-xs text-slate-300">{run.shown}</pre>
      <div className="h-1 shrink-0 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={finished} aria-valuemax={rows.length}>
        <div className="h-full bg-sky-500 transition-[width]" style={{ width: `${(100 * finished) / Math.max(1, rows.length)}%` }} />
      </div>
      {run.error && <p className="shrink-0 select-text text-red-400">{run.error}</p>}
      {run.held > 0 && !run.running && (
        <div role="alertdialog" aria-label={t("run.held", { n: run.held })} className="flex shrink-0 items-center gap-2 rounded-md border border-amber-500/60 bg-amber-950/40 px-3 py-2">
          <p className="mr-auto">{t("run.held", { n: run.held })}</p>
          <button type="button" className={quiet} onClick={dropHeld}>{t("run.held_drop")}</button>
          <button type="button" className={danger} onClick={(e) => e.detail <= 1 && continueBulkRun()}>{t("run.held_go", { n: run.held })}</button>
        </div>
      )}
      <div className="flex shrink-0 flex-wrap items-center gap-1.5">
        <button type="button" aria-pressed={!filter} className={`${chip} ${!filter ? "border-sky-500 bg-sky-900/60 text-sky-200" : "border-slate-700"}`} onClick={() => setFilter(null)}>
          {t("run.filter_all")} {rows.length}
        </button>
        {FILTERS.map((outcome) => (
          <button
            key={outcome}
            type="button"
            aria-pressed={filter === outcome}
            title={t(`run.filter_${outcome}_hint`)}
            className={`${chip} ${filter === outcome ? "border-sky-500 bg-sky-900/60 text-sky-200" : "border-slate-700"} ${count(outcome) === 0 ? "opacity-50" : ""}`}
            onClick={() => setFilter(filter === outcome ? null : outcome)}
          >
            <span className={`mr-1.5 inline-block h-2 w-2 rounded-full ${DOT[outcome]}`} />
            {t(`run.filter_${outcome}`)} {count(outcome)}
          </button>
        ))}
        <input className={`${input} ml-auto max-w-56 py-1 text-xs`} type="search" placeholder={t("run.search")} aria-label={t("run.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
        <label className="flex items-center gap-1.5 text-xs" title={t("run.group_hint")}>
          <input type="checkbox" checked={grouped} onChange={(e) => setGrouped(e.target.checked)} />
          {t("run.group")}
        </label>
      </div>
      <div className="flex min-h-0 flex-1 flex-col rounded-lg border border-slate-800 text-xs">
        {grouped ? (
          <ul className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3" data-groups>
            {groups.map((group) => (
              <li key={group.text} className="space-y-1">
                <p>
                  <span className="mr-2 rounded bg-slate-700/60 px-1.5 font-semibold tabular-nums">{t("bulk.hosts", { n: group.rows.length })}</span>
                  <span className="text-slate-400">{group.rows.map((r) => r.name).join(", ")}</span>
                </p>
                <Output text={group.text} />
              </li>
            ))}
            {groups.length === 0 && <li className="text-slate-500">{t("run.no_output")}</li>}
          </ul>
        ) : (
          <>
            <div className="flex shrink-0 gap-3 border-b border-slate-800 px-3 py-1.5 text-slate-500">
              {head("name", t("editor.name"), "w-44")}
              <span className="w-36 shrink-0">{t("run.address")}</span>
              {head("status", t("run.status"), "w-36")}
              {head("time", t("run.time"), "w-14")}
              <span>{t("run.output")}</span>
            </div>
            <ul className="min-h-0 flex-1 overflow-y-auto" data-results>
              {shown.map((row) => {
                const state = shownOf(row);
                const more = details(row);
                const isOpen = open.has(row.id);
                return (
                  <li key={row.id} className="border-b border-slate-800/60 [content-visibility:auto]">
                    <button type="button" aria-expanded={isOpen} disabled={!row.result} className="flex w-full items-center gap-3 px-3 py-1.5 text-left hover:bg-slate-800/60" onClick={() => toggle(row.id)}>
                      <span className="flex w-44 shrink-0 items-center gap-2">
                        <span className={`h-2 w-2 shrink-0 rounded-full ${DOT[state]}`} />
                        <span className="truncate" title={row.name}>{row.name}</span>
                      </span>
                      <span className="w-36 shrink-0 truncate font-mono text-slate-500">{row.host}</span>
                      <span className={`w-36 shrink-0 truncate ${TEXT[state]}`}>{statusText(row)}</span>
                      <span className="w-14 shrink-0 tabular-nums text-slate-500">{row.result && row.result.ms > 0 ? `${seconds(row.result.ms)} s` : ""}</span>
                      <span className="truncate font-mono text-slate-300">{row.result && (more?.split("\n")[0] ?? shortText(row.result, outcomeOf(row.result)))}</span>
                    </button>
                    {isOpen && row.result && (
                      <div className="space-y-1.5 px-3 pb-2 pl-7">
                        {more && <p className="select-text whitespace-pre-wrap text-amber-300">{more}</p>}
                        {row.result.text ? <Output text={row.result.text} /> : <p className="text-slate-500">{t("run.no_output")}</p>}
                        {row.result.truncated && <p className="text-amber-400">{t("run.truncated")}</p>}
                      </div>
                    )}
                  </li>
                );
              })}
              {shown.length === 0 && <li className="p-3 text-slate-500">{t("run.no_match")}</li>}
            </ul>
          </>
        )}
      </div>
    </Frame>
  );
}

function Output({ text }: { text: string }) {
  return (
    <div className="relative">
      <pre className="max-h-72 select-text overflow-auto whitespace-pre rounded border border-slate-800 bg-slate-950 p-2 pr-20 font-mono text-[11px] text-slate-200">{text || t("run.no_output")}</pre>
      {text && (
        <span className="absolute right-3 top-1 rounded bg-slate-900">
          <CopyButton text={text} />
        </span>
      )}
    </div>
  );
}
