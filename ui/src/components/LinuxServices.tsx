import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorCode, errorText, isAppError, missingLogin, type AppError, type MissingLogin, type Target, type Tree, type TypedLogin } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t } from "../i18n";
import { filterEntries, filterServices, isUp, JOURNAL_STEPS, memoryText, needsLook, nextStep, questionText, sortServices, sudoNeed, type JournalEntry, type JournalQuery, type LinuxService, type LinuxView, type SudoNeed } from "../linuxServices";
import type { EventLevel, ServiceAction } from "../windowsServer";
import CopyButton from "./CopyButton";
import Movable from "./Movable";
import PasswordPrompt from "./PasswordPrompt";
import ServerIdentityPrompt, { asksForTrust } from "./ServerIdentityPrompt";
import { input } from "./settingsForm";

export interface LinuxServicesStart {
  target: Target;
  /** Name of the host. */
  title: string;
  address: string;
}

const small = "rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800 disabled:opacity-40";
const button = "rounded-md border border-slate-700 px-3 py-1 text-xs hover:bg-slate-800 disabled:opacity-40";
const select = "rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none focus:border-sky-500";

/** Only a new connection helps. */
const LOST = ["disconnected", "session_not_found", "timed_out", "protocol"];

interface Shown {
  code: string | null;
  text: string;
}
const problemOf = (err: unknown): Shown => ({ code: errorCode(err), text: errorText(err) });

/** Something that may need `sudo`. It deals with every other failure itself. */
type Job = () => Promise<SudoNeed | null>;

/** Services and journal of a Linux server over SSH. Read when opened and with "Refresh", never by itself. */
export default function LinuxServices({ start, onTree, onClose }: { start: LinuxServicesStart; onTree: (tree: Tree) => void; onClose: () => void }) {
  const { target, title, address } = start;
  /** Names the connection of this window. */
  const [id] = useState(() => crypto.randomUUID());
  /** Counts the connections: both lists start anew. 0 is none. */
  const [round, setRound] = useState(0);
  const [tab, setTab] = useState<"services" | "logs">("services");
  const [error, setError] = useState<Shown | null>(null);
  const [asking, setAsking] = useState<MissingLogin | null>(null);
  const [identity, setIdentity] = useState<AppError | null>(null);
  const [trustProblem, setTrustProblem] = useState<string | null>(null);
  const [sudo, setSudo] = useState<{ need: SudoNeed; job: Job } | null>(null);
  const [asRoot, setAsRoot] = useState(false);
  const [trying, setTrying] = useState(false);
  const [names, setNames] = useState<string[]>([]);
  const [logOf, setLogOf] = useState<string | null>(null);
  const login = useRef<TypedLogin | null>(null);
  const password = useRef<HTMLInputElement>(null);
  const closed = useRef(false);

  const connect = useCallback(async () => {
    setError(null);
    setSudo(null);
    setAsRoot(false);
    setRound(0);
    try {
      await api.linuxServicesOpen(id, target, login.current);
      // Closed during the login: nobody else would end the connection.
      if (closed.current) return void api.linuxServicesClose(id);
      setRound((n) => n + 1);
    } catch (err) {
      if (closed.current) return;
      const missing = missingLogin(err);
      if (missing) setAsking(missing);
      else if (isAppError(err) && asksForTrust(err.code)) setIdentity(err);
      else setError(problemOf(err));
    }
  }, [id, target]);

  useEffect(() => {
    closed.current = false;
    void connect();
    return () => {
      closed.current = true;
      void api.linuxServicesClose(id).catch(() => undefined);
    };
  }, [connect, id]);
  useLayer(ESC.dialog, onClose);

  async function trust() {
    if (!identity) return;
    try {
      await api.trustHost(identity.host ?? "", identity.port ?? 22, identity.fingerprint ?? "");
      setIdentity(null);
      setTrustProblem(null);
      void connect();
    } catch (err) {
      setTrustProblem(errorText(err));
    }
  }

  const run = useCallback(async (job: Job) => {
    setSudo(null);
    const need = await job();
    if (!closed.current && need) setSudo({ need, job });
    return !need;
  }, []);

  async function withSudo(typed: string | null) {
    if (!sudo) return;
    const { job } = sudo;
    setTrying(true);
    try {
      await api.linuxServicesSudo(id, typed);
      if (await run(job)) setAsRoot(true);
    } catch (err) {
      if (!closed.current) setError(problemOf(err));
    } finally {
      setTrying(false);
    }
  }

  const tabs = [
    ["services", t("winsrv.services")],
    ["logs", t("linsrv.logs")],
  ] as const;

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" data-linux-services aria-label={t("linsrv.title", { host: title })} className="relative flex h-[85vh] w-[68rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="flex items-baseline gap-2 text-base font-semibold">
          <span className="truncate">{t("linsrv.title", { host: title })}</span>
          {address !== title && <span className="shrink-0 font-mono text-xs font-normal text-slate-500">{address}</span>}
          {asRoot && <span className="shrink-0 text-xs font-normal text-amber-400">{t("docker.as_root")}</span>}
        </h2>
        <div className="flex shrink-0 gap-1 border-b border-slate-800 text-xs" role="tablist">
          {tabs.map(([key, label]) => (
            <button key={key} type="button" role="tab" aria-selected={tab === key} className={`-mb-px border-b-2 px-3 py-1.5 ${tab === key ? "border-sky-500 text-slate-100" : "border-transparent text-slate-400 hover:text-slate-200"}`} onClick={() => setTab(key)}>
              {label}
            </button>
          ))}
        </div>
        {error && (
          <Problem error={error}>
            <button type="button" className={small} onClick={() => void connect()}>
              {t("winsrv.again")}
            </button>
          </Problem>
        )}
        {round === 0 && !error && (
          <p role="status" className="text-xs text-slate-400">
            {t("winsrv.connecting")}
          </p>
        )}
        {sudo && (
          <form
            data-sudo
            className="flex flex-wrap items-center gap-2 rounded-md bg-slate-800/60 px-3 py-2 text-xs text-slate-300"
            onSubmit={(e) => {
              e.preventDefault();
              const typed = sudo.need === "offer" ? null : (password.current?.value ?? "");
              if (typed === "") return;
              if (password.current) password.current.value = "";
              void withSudo(typed);
            }}
          >
            {sudo.need === "offer" ? (
              <span className="mr-auto">{t("linsrv.sudo_offer")}</span>
            ) : (
              <>
                <label className="flex items-center gap-2">
                  {t("fileedit.sudo_password")}
                  <input ref={password} autoFocus type="password" autoComplete="off" className="w-56 rounded bg-slate-950 px-2 py-1 outline-none ring-1 ring-slate-700 focus:ring-sky-500" />
                </label>
                {sudo.need === "wrong" ? (
                  <span role="alert" className="mr-auto text-red-400">{t("docker.sudo_wrong")}</span>
                ) : (
                  <span className="mr-auto text-slate-400">{t("docker.sudo_hint")}</span>
                )}
              </>
            )}
            <button type="submit" className={small} disabled={trying}>
              {t("docker.sudo_try")}
            </button>
            <button type="button" className={small} disabled={trying} onClick={() => setSudo(null)}>
              {t("common.cancel")}
            </button>
          </form>
        )}
        {round > 0 && (
          <>
            <div className={tab === "services" ? "flex min-h-0 flex-1 flex-col gap-3" : "hidden"}>
              <Services
                key={round}
                id={id}
                at={{ host: title, address }}
                run={run}
                onNames={setNames}
                onReconnect={() => void connect()}
                onLogs={(name) => {
                  setLogOf(name);
                  setTab("logs");
                }}
              />
            </div>
            <div className={tab === "logs" ? "flex min-h-0 flex-1 flex-col gap-3" : "hidden"}>
              <Logs key={round} id={id} shown={tab === "logs"} names={names} service={logOf} onService={setLogOf} run={run} onReconnect={() => void connect()} />
            </div>
          </>
        )}
        <div className="mt-auto flex items-center justify-end gap-4">
          <p className="mr-auto text-xs text-slate-500">{t("linsrv.hint")}</p>
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
        {asking && (
          <div data-ask className="absolute inset-0 flex items-center justify-center">
            <PasswordPrompt
              target={target}
              missing={asking}
              onTree={onTree}
              onDone={(typed) => {
                login.current = typed;
                setAsking(null);
                void connect();
              }}
            />
          </div>
        )}
      </Movable>
      {identity && (
        <div className="fixed inset-0 z-50">
          <ServerIdentityPrompt error={identity} problem={trustProblem} onTrust={() => void trust()} onCancel={onClose} />
        </div>
      )}
    </div>
  );
}

function Problem({ error, onReconnect, children }: { error: Shown; onReconnect?: () => void; children?: React.ReactNode }) {
  return (
    <div className="flex items-start gap-2 text-xs">
      <p role="alert" className="min-w-0 flex-1 select-text whitespace-pre-line break-words text-red-400">
        {error.text}
      </p>
      <CopyButton text={error.text} />
      {onReconnect && LOST.includes(error.code ?? "") && (
        <button type="button" className={small} onClick={onReconnect}>
          {t("docker.reconnect")}
        </button>
      )}
      {children}
    </div>
  );
}

const STATE_DOT: Record<LinuxService["state"], string> = { running: "bg-emerald-500", done: "bg-slate-500", stopped: "bg-slate-500", failed: "bg-red-500", restarting: "bg-red-500", starting: "bg-amber-400", stopping: "bg-amber-400" };
/** States that the Windows window has no word for. */
const OWN_STATE = ["done", "failed", "restarting"];
const stateText = (state: LinuxService["state"]) => t(`${OWN_STATE.includes(state) ? "linsrv" : "winsrv"}.state.${state}`);
const startText = (start: NonNullable<LinuxService["start"]>) => t(`${start === "needed" || start === "masked" ? "linsrv" : "winsrv"}.start.${start}`);

interface Parts {
  id: string;
  run: (job: Job) => Promise<boolean>;
  onReconnect: () => void;
}

function Services({ id, at, run, onNames, onReconnect, onLogs }: Parts & { at: { host: string; address: string }; onNames: (names: string[]) => void; onLogs: (name: string) => void }) {
  const [list, setList] = useState<LinuxService[] | null>(null);
  const [filter, setFilter] = useState("");
  const [view, setView] = useState<LinuxView>("all");
  const [withSystem, setWithSystem] = useState(false);
  /** `name` null: the list is read. */
  const [busy, setBusy] = useState<{ name: string | null } | null>(null);
  /** `of`: the service whose log may tell more. */
  const [error, setError] = useState<(Shown & { of?: string }) | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const gone = useRef(false);

  const read = useCallback(async () => {
    setBusy({ name: null });
    setError(null);
    try {
      const found = sortServices(await api.linuxServices(id));
      if (gone.current) return;
      setList(found);
      onNames(found.map(({ name }) => name));
    } catch (err) {
      if (!gone.current) setError(problemOf(err));
    } finally {
      if (!gone.current) setBusy(null);
    }
  }, [id, onNames]);

  useEffect(() => {
    gone.current = false;
    void read();
    return () => {
      gone.current = true;
    };
  }, [read]);

  async function act(service: LinuxService, action: ServiceAction) {
    const { name, dependents } = service;
    const agreed = await ask(questionText(action, service, at, t), {
      title: t("winsrv.services"),
      kind: "warning",
      okLabel: t(`winsrv.${action}`),
      cancelLabel: t("common.cancel"),
    });
    // Not after the window was closed or the vault locked meanwhile.
    if (!agreed || gone.current) return;
    await run(async () => {
      setBusy({ name });
      setError(null);
      let problem: Shown | null = null;
      try {
        await api.linuxServiceAct(id, name, action, dependents);
      } catch (err) {
        problem = problemOf(err);
      }
      if (gone.current) return null;
      const need = sudoNeed(problem?.code ?? null);
      if (need) {
        setBusy(null);
        return need;
      }
      // Also after a failure: the state may have changed.
      await read();
      const failed = problem?.code === "svc_start_failed" || problem?.code === "svc_failed";
      if (problem && !gone.current) setError({ ...problem, of: failed ? name : undefined });
      return null;
    });
  }

  const shown = useMemo(() => filterServices(list ?? [], view, filter, withSystem), [list, view, filter, withSystem]);
  const visible = useMemo(() => (list ?? []).filter((s) => withSystem || !s.system), [list, withSystem]);
  const attention = visible.filter(needsLook).length;
  const hidden = useMemo(() => (withSystem ? [] : (list ?? []).filter((s) => s.system)), [list, withSystem]);
  const hiddenBad = hidden.filter(needsLook).length;
  /** What the search or the view would find among the hidden ones. */
  const elsewhere = useMemo(() => filterServices(hidden, view, filter, true).length, [hidden, view, filter]);

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <input autoComplete="off" spellCheck={false} className={`${input} min-w-0 max-w-72 flex-1`} aria-label={t("winsrv.filter")} placeholder={t("winsrv.filter")} value={filter} onChange={(e) => setFilter(e.target.value)} />
        <select className={select} aria-label={t("winsrv.view")} value={view} onChange={(e) => setView(e.target.value as LinuxView)}>
          {(["all", "attention", "running", "stopped"] as const).map((key) => (
            <option key={key} value={key}>
              {t(key === "attention" ? "linsrv.view.attention" : `winsrv.view.${key}`)}
            </option>
          ))}
        </select>
        <label className="flex items-center gap-1.5 text-xs text-slate-300">
          <input type="checkbox" data-system className="accent-sky-500" checked={withSystem} onChange={(e) => setWithSystem(e.target.checked)} />
          {t("winsrv.with_system")}
        </label>
        <span role="status" className="mr-auto text-xs text-slate-400">
          {busy && busy.name === null ? (
            t("winsrv.reading")
          ) : list ? (
            <>
              {t("winsrv.count", { n: visible.length })}
              {hidden.length > 0 && ` · ${t("winsrv.hidden", { n: hidden.length })}`}
              {attention > 0 && view !== "attention" && (
                <>
                  {" · "}
                  <button type="button" className="text-amber-400 underline-offset-2 hover:underline" onClick={() => setView("attention")}>
                    {t("linsrv.attention", { n: attention })}
                  </button>
                </>
              )}
              {hiddenBad > 0 && (
                <>
                  {" · "}
                  <button
                    type="button"
                    className="text-amber-400 underline-offset-2 hover:underline"
                    onClick={() => {
                      setWithSystem(true);
                      setView("attention");
                    }}
                  >
                    {t("linsrv.hidden_bad", { n: hiddenBad })}
                  </button>
                </>
              )}
            </>
          ) : null}
        </span>
        <button type="button" className={button} disabled={busy !== null} onClick={() => void read()}>
          {t("winsrv.refresh")}
        </button>
      </div>
      {error && (
        <Problem error={error} onReconnect={onReconnect}>
          {error.of && (
            <button type="button" className={small} onClick={() => onLogs(error.of!)}>
              {t("linsrv.its_logs")}
            </button>
          )}
        </Problem>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto rounded-md border border-slate-800" data-services>
        {list && shown.length === 0 && (
          <p className="px-3 py-6 text-center text-xs text-slate-400">
            {t(visible.length > 0 || withSystem ? "winsrv.no_match" : "winsrv.none_installed")}{" "}
            {elsewhere > 0 && (
              <button type="button" className="text-sky-400 underline-offset-2 hover:underline" onClick={() => setWithSystem(true)}>
                {t("winsrv.show_hidden", { n: elsewhere })}
              </button>
            )}
          </p>
        )}
        {shown.length > 0 && (
          <table className="w-full table-fixed text-left text-xs">
            <colgroup>
              <col />
              <col className="w-44" />
              <col className="w-36" />
              <col className="w-60" />
            </colgroup>
            <thead className="sticky top-0 z-10 bg-slate-900 text-slate-400">
              <tr>
                <th className="py-1.5 pl-3 font-normal">{t("winsrv.name")}</th>
                <th className="font-normal">{t("winsrv.state")}</th>
                <th className="font-normal">{t("winsrv.start_kind")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {shown.map((service) => {
                const { name, state, start } = service;
                const look = needsLook(service);
                return (
                  <Fragment key={name}>
                    <tr data-service={name} className="border-t border-slate-800 hover:bg-slate-800/40">
                      <td className="py-1.5 pl-3 pr-2">
                        <button type="button" className="flex w-full items-center gap-2 text-left" aria-expanded={open === name} title={`${name}\n${service.title}`} onClick={() => setOpen(open === name ? null : name)}>
                          <span aria-hidden className={`h-2 w-2 shrink-0 rounded-full ${STATE_DOT[state]}`} />
                          <span className="max-w-[60%] shrink-0 truncate text-slate-200">{name}</span>
                          {service.title !== name && <span className="truncate text-slate-400">{service.title}</span>}
                        </button>
                      </td>
                      <td className={`truncate pr-2 ${look ? "text-red-400" : state === "running" ? "text-slate-300" : "text-slate-400"}`}>{stateText(state)}</td>
                      <td className="truncate pr-2 text-slate-400">{start && startText(start)}</td>
                      <td className="whitespace-nowrap pr-3 text-right">
                        {busy?.name === name ? (
                          <span role="status" className="text-amber-400">
                            {t("winsrv.wait")}
                          </span>
                        ) : (
                          <span className="inline-flex items-center gap-1.5">
                            {!isUp(service) ? (
                              <button type="button" className={small} disabled={busy !== null || start === "masked"} title={start === "masked" ? t("linsrv.masked_hint") : undefined} onClick={() => void act(service, "start")}>
                                {t("winsrv.start")}
                              </button>
                            ) : service.protected ? (
                              <span className="text-slate-400" title={t("error.svc_protected")}>
                                {t("linsrv.protected")}
                              </span>
                            ) : (
                              <>
                                <button type="button" className={small} disabled={busy !== null || state === "stopping"} onClick={() => void act(service, "restart")}>
                                  {t("winsrv.restart")}
                                </button>
                                <button type="button" className={small} disabled={busy !== null || state === "stopping"} onClick={() => void act(service, "stop")}>
                                  {t("winsrv.stop")}
                                </button>
                              </>
                            )}
                            <button type="button" className={small} title={t("linsrv.its_logs")} onClick={() => onLogs(name)}>
                              {t("docker.log")}
                            </button>
                          </span>
                        )}
                      </td>
                    </tr>
                    {open === name && (
                      <tr>
                        <td colSpan={4} className="bg-slate-950/40 px-7 py-2 text-slate-400">
                          <Detail service={service} />
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}

function Detail({ service }: { service: LinuxService }) {
  const rows: [string, string][] = [
    [t("winsrv.exit_code"), service.failure ? `${service.failure[0]} (${service.failure[1]})` : ""],
    [t("winsrv.account"), service.user || "root"],
    ["PID", service.pid ? String(service.pid) : ""],
    [t("linsrv.since"), service.since],
    [t("linsrv.memory"), service.memory ? memoryText(service.memory) : ""],
    [t("linsrv.file"), service.file],
    [t("winsrv.needed_by"), service.dependents.join(", ")],
    [t("linsrv.triggers"), service.triggers.join(", ")],
  ];
  return (
    <div className="space-y-1.5">
      <p className="select-text">{service.title}</p>
      <dl className="grid grid-cols-[max-content_1fr] gap-x-3 gap-y-0.5">
        {rows
          .filter(([, value]) => value)
          .map(([label, value]) => (
            <Fragment key={label}>
              <dt className="text-slate-500">{label}</dt>
              <dd className="select-text break-words text-slate-300">{value}</dd>
            </Fragment>
          ))}
      </dl>
    </div>
  );
}

const LEVEL_DOT: Record<EventLevel, string> = { critical: "bg-red-600", error: "bg-red-500", warning: "bg-amber-400", information: "bg-slate-500" };
const RANGES = [1, 24, 24 * 7, 24 * 30, null];

function Logs({ id, shown: visible, names, service, onService, run, onReconnect }: Parts & { shown: boolean; names: string[]; service: string | null; onService: (name: string | null) => void }) {
  /** Of one service all entries count: most programs write their errors without a level. */
  const [least, setLeast] = useState<{ one: EventLevel; all: EventLevel }>({ one: "information", all: "warning" });
  const [hours, setHours] = useState<number | null>(24 * 7);
  const [count, setCount] = useState(JOURNAL_STEPS[0]);
  const [turnOf, setTurnOf] = useState(0);
  const [list, setList] = useState<JournalEntry[] | null>(null);
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Shown | null>(null);
  const [open, setOpen] = useState<JournalEntry | null>(null);
  /** Counts the questions: answers to an older one are of no use. */
  const turn = useRef(0);
  const box = useRef<HTMLDivElement>(null);
  /** Distance to the end that stays when older entries come in above; null: go to the end. */
  const stay = useRef<number | null>(null);
  const date = useMemo(() => new Intl.DateTimeFormat(getLang(), { dateStyle: "short", timeStyle: "medium" }), []);
  const level = service ? least.one : least.all;

  useEffect(() => {
    if (!visible) return;
    const mine = ++turn.current;
    const query: JournalQuery = { service, least: level, hours, count };
    void run(async () => {
      setBusy(true);
      setError(null);
      try {
        const found = await api.linuxJournal(id, query);
        if (mine !== turn.current) return null;
        setList(found);
        setOpen(null);
        return null;
      } catch (err) {
        if (mine !== turn.current) return null;
        const problem = problemOf(err);
        setList(null);
        const need = sudoNeed(problem.code);
        if (!need) setError(problem);
        return need;
      } finally {
        if (mine === turn.current) setBusy(false);
      }
    });
    return () => {
      turn.current++;
    };
  }, [id, visible, service, level, hours, count, turnOf, run]);

  // The newest entry is at the end, where it is looked for.
  useLayoutEffect(() => {
    const pane = box.current;
    if (pane && list) pane.scrollTop = stay.current === null ? pane.scrollHeight : pane.scrollHeight - stay.current;
    stay.current = null;
  }, [list]);

  /** Another question begins with few entries again. */
  const again = () => setCount(JOURNAL_STEPS[0]);
  const found = useMemo(() => filterEntries(list ?? [], filter), [list, filter]);
  const next = nextStep(count);
  const more = !!list && list.length >= count;
  const line = useCallback((entry: JournalEntry) => `${date.format(new Date(entry.time))}  ${entry.source}  ${entry.text}`, [date]);
  const all = useMemo(() => found.map(line).join("\n"), [found, line]);

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <select
          className={`${select} max-w-60`}
          aria-label={t("winsrv.name")}
          data-log-service
          value={service ?? ""}
          onChange={(e) => {
            again();
            onService(e.target.value || null);
          }}
        >
          <option value="">{t("linsrv.whole_server")}</option>
          {names.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
        <select
          className={select}
          aria-label={t("winsrv.level")}
          value={level}
          onChange={(e) => {
            again();
            setLeast({ ...least, [service ? "one" : "all"]: e.target.value as EventLevel });
          }}
        >
          <option value="error">{t("winsrv.least.error")}</option>
          <option value="warning">{t("winsrv.least.warning")}</option>
          <option value="information">{t("linsrv.least.information")}</option>
        </select>
        <select
          className={select}
          aria-label={t("winsrv.range")}
          value={hours ?? ""}
          onChange={(e) => {
            again();
            setHours(e.target.value ? Number(e.target.value) : null);
          }}
        >
          {RANGES.map((range) => (
            <option key={range} value={range ?? ""}>
              {range === null ? t("winsrv.range.all") : range === 1 ? t("linsrv.range.hour") : range === 24 ? t("winsrv.range.day") : t("winsrv.range.days", { n: range / 24 })}
            </option>
          ))}
        </select>
        <input autoComplete="off" spellCheck={false} className={`${input} min-w-0 max-w-64 flex-1`} aria-label={t("linsrv.log_filter")} placeholder={t("linsrv.log_filter")} value={filter} onChange={(e) => setFilter(e.target.value)} />
        <span role="status" className="mr-auto text-xs text-slate-400">
          {busy ? t("winsrv.reading") : list && t(filter.trim() ? "linsrv.lines_found" : "linsrv.lines", { n: list.length, found: found.length })}
        </span>
        {found.length > 0 && <CopyButton text={all} />}
        <button type="button" className={button} disabled={busy} onClick={() => setTurnOf((n) => n + 1)}>
          {t("winsrv.refresh")}
        </button>
      </div>
      {error && <Problem error={error} onReconnect={onReconnect} />}
      <div ref={box} className="min-h-0 flex-1 overflow-y-auto rounded-md border border-slate-800" data-journal>
        {list && !busy && found.length === 0 && <p className="px-3 py-6 text-center text-xs text-slate-400">{t(list.length === 0 ? "linsrv.no_lines" : "linsrv.no_line_match")}</p>}
        {more && (
          <div className="p-2 text-center text-xs text-slate-400">
            {next ? (
              <button
                type="button"
                className={small}
                disabled={busy}
                onClick={() => {
                  stay.current = box.current ? box.current.scrollHeight - box.current.scrollTop : null;
                  setCount(next);
                }}
              >
                {t("linsrv.older")}
              </button>
            ) : (
              t("linsrv.full", { n: count })
            )}
          </div>
        )}
        {found.map((entry, i) => {
          const expanded = open === entry;
          return (
            <div key={i} data-entry-level={entry.level} className="border-t border-slate-800 text-xs first:border-t-0">
              <button type="button" aria-expanded={expanded} className="flex w-full items-center gap-3 px-3 py-1 text-left hover:bg-slate-800/40" onClick={() => setOpen(expanded ? null : entry)}>
                <span role="img" aria-label={t(`winsrv.level.${entry.level}`)} title={t(`winsrv.level.${entry.level}`)} className={`h-2 w-2 shrink-0 rounded-full ${LEVEL_DOT[entry.level]}`} />
                <span className="w-32 shrink-0 tabular-nums text-slate-400">{date.format(new Date(entry.time))}</span>
                <span className="w-36 shrink-0 truncate text-slate-300" title={entry.source}>
                  {entry.source}
                </span>
                <span className="min-w-0 flex-1 truncate font-mono text-slate-200">{entry.text}</span>
              </button>
              {expanded && (
                <div className="flex items-start gap-2 bg-slate-950/40 py-2 pl-8 pr-3">
                  <p className="min-w-0 flex-1 select-text whitespace-pre-wrap break-words font-mono text-slate-300">{entry.text}</p>
                  <CopyButton text={line(entry)} />
                </div>
              )}
            </div>
          );
        })}
      </div>
    </>
  );
}
