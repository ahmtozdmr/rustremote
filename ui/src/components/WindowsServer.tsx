import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorCode, errorText, type SmbCredentials, type Target } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { getLang, t } from "../i18n";
import { filterEvents, filterServices, needsLook, questionText, sortServices, splitServices, startsToAsk, type EventLevel, type EventQuery, type ServerEvent, type ServerPorts, type ServiceAction, type ServiceDetail, type ServiceStart, type ServiceView, type WindowsService } from "../windowsServer";
import CopyButton from "./CopyButton";
import Movable from "./Movable";
import { SmbLoginDialog } from "./SmbDialogs";
import { input } from "./settingsForm";

export interface WindowsServerStart {
  target: Target;
  /** Name of the host. */
  title: string;
  address: string;
}

const small = "rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800 disabled:opacity-40";
const button = "rounded-md border border-slate-700 px-3 py-1 text-xs hover:bg-slate-800 disabled:opacity-40";
const select = "rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none focus:border-sky-500";

/** Another login may help. */
const LOGIN_PROBLEM = ["win_logon", "win_account", "win_denied"];
/** Start types asked at once: a question takes a few round trips. */
const STARTS_AT_ONCE = 8;
const TEXTS_AT_ONCE = 10;

interface Typed {
  username: string;
  domain: string;
}

/** Services and event log of a Windows server, without a remote desktop. Read when opened and with "Refresh", never by itself. */
export default function WindowsServer({ start, onClose }: { start: WindowsServerStart; onClose: () => void }) {
  const { target, title, address } = start;
  /** Names the connection of this window. */
  const [id] = useState(() => crypto.randomUUID());
  const [ports, setPorts] = useState<ServerPorts | null>(null);
  const [tab, setTab] = useState<"services" | "events">("services");
  const [error, setError] = useState<{ code: string | null; text: string } | null>(null);
  const [login, setLogin] = useState<Typed | null>(null);
  /** Counts the logins: both lists start anew. */
  const [round, setRound] = useState(0);
  /** Words for the search in the events, set from a service. */
  const [eventFilter, setEventFilter] = useState("");
  const closed = useRef(false);
  /** Of the last login typed here, to be offered again. */
  const typed = useRef<Typed>({ username: "", domain: "" });

  const connect = useCallback(
    async (creds: SmbCredentials | null) => {
      setError(null);
      if (creds && "username" in creds) typed.current = { username: creds.username, domain: creds.domain ?? "" };
      const opened = await api.windowsServerOpen(id, target, creds);
      // Closed during the port check: nobody else would forget the login.
      if (closed.current) return void api.windowsServerClose(id);
      if ("status" in opened) {
        if (opened.status === "credentials_required") setLogin({ username: opened.username ?? "", domain: opened.domain ?? "" });
        return;
      }
      setPorts(opened);
      setRound((n) => n + 1);
      setLogin(null);
    },
    [id, target],
  );
  const begin = useCallback(() => {
    connect(null).catch((err: unknown) => {
      if (!closed.current) setError({ code: errorCode(err), text: errorText(err) });
    });
  }, [connect]);

  useEffect(() => {
    closed.current = false;
    begin();
    return () => {
      closed.current = true;
      void api.windowsServerClose(id).catch(() => undefined);
    };
  }, [begin, id]);
  useLayer(ESC.dialog, onClose);

  const askLogin = () => setLogin(typed.current);
  const tabs = [
    ["services", t("winsrv.services")],
    ["events", t("winsrv.events")],
  ] as const;

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("winsrv.title", { host: title })} className="flex h-[85vh] w-[68rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="flex items-baseline gap-2 text-base font-semibold">
          <span className="truncate">{t("winsrv.title", { host: title })}</span>
          {address !== title && <span className="shrink-0 font-mono text-xs font-normal text-slate-500">{address}</span>}
        </h2>
        <div className="flex shrink-0 gap-1 border-b border-slate-800 text-xs" role="tablist">
          {tabs.map(([key, label]) => (
            <button key={key} type="button" role="tab" aria-selected={tab === key} className={`-mb-px border-b-2 px-3 py-1.5 ${tab === key ? "border-sky-500 text-slate-100" : "border-transparent text-slate-400 hover:text-slate-200"}`} onClick={() => setTab(key)}>
              {label}
            </button>
          ))}
        </div>
        {error && (
          <Problem error={error} onLogin={askLogin}>
            <button type="button" className={small} onClick={begin}>
              {t("winsrv.again")}
            </button>
          </Problem>
        )}
        {!ports && !error && (
          <p role="status" className="text-xs text-slate-400">
            {t("winsrv.looking")}
          </p>
        )}
        {ports && (
          <>
            <div className={tab === "services" ? "flex min-h-0 flex-1 flex-col gap-3" : "hidden"}>
              <Services
                key={round}
                id={id}
                ports={ports}
                at={{ host: title, address }}
                onLogin={askLogin}
                onEvents={(name) => {
                  setEventFilter(name);
                  setTab("events");
                }}
              />
            </div>
            <div className={tab === "events" ? "flex min-h-0 flex-1 flex-col gap-3" : "hidden"}>
              <Events key={round} id={id} shown={tab === "events"} filter={eventFilter} onFilter={setEventFilter} onLogin={askLogin} />
            </div>
          </>
        )}
        <div className="mt-auto flex items-center justify-end gap-4">
          <p className="mr-auto text-xs text-slate-500">{t("winsrv.hint")}</p>
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
      {login && <SmbLoginDialog title={title} username={login.username} domain={login.domain} onLogin={connect} onClose={() => (ports || error ? setLogin(null) : onClose())} />}
    </div>
  );
}

interface Shown {
  code: string | null;
  text: string;
}
const problemOf = (err: unknown): Shown => ({ code: errorCode(err), text: errorText(err) });

function Problem({ error, onLogin, children }: { error: Shown; onLogin: () => void; children?: React.ReactNode }) {
  return (
    <div className="flex items-start gap-2 text-xs">
      <p role="alert" className="min-w-0 flex-1 select-text whitespace-pre-line break-words text-red-400">
        {error.text}
      </p>
      <CopyButton text={error.text} />
      {LOGIN_PROBLEM.includes(error.code ?? "") && (
        <button type="button" className={small} onClick={onLogin}>
          {t("winsrv.other_login")}
        </button>
      )}
      {children}
    </div>
  );
}

const STATE_DOT: Record<WindowsService["state"], string> = { running: "bg-emerald-500", stopped: "bg-slate-500", starting: "bg-amber-400", stopping: "bg-amber-400", paused: "bg-amber-400" };

function Services({ id, ports, at, onLogin, onEvents }: { id: string; ports: ServerPorts; at: { host: string; address: string }; onLogin: () => void; onEvents: (name: string) => void }) {
  const [list, setList] = useState<WindowsService[] | null>(null);
  const [starts, setStarts] = useState<ReadonlyMap<string, ServiceStart>>(new Map());
  const [filter, setFilter] = useState("");
  const [view, setView] = useState<ServiceView>("all");
  /** Also the services that came with Windows. */
  const [withSystem, setWithSystem] = useState(false);
  /** `name` null: the list is read. */
  const [busy, setBusy] = useState<{ name: string | null } | null>(null);
  const [error, setError] = useState<Shown | null>(null);
  /** Services that a restart has stopped and that did not start again. */
  const [missing, setMissing] = useState<string[]>([]);
  const [open, setOpen] = useState<string | null>(null);
  const [detail, setDetail] = useState<ServiceDetail | string | null>(null);
  const openNow = useRef<string | null>(null);
  const gone = useRef(false);
  const known = useRef(new Map<string, ServiceStart>());
  const reading = useRef(0);

  /** Read start types a few at a time, so that a click in between does not wait for all. */
  const readStarts = useCallback(
    async (services: WindowsService[]) => {
      const turn = ++reading.current;
      const names = startsToAsk(services, known.current);
      for (let i = 0; i < names.length; i += STARTS_AT_ONCE) {
        const found = await api.windowsServiceStarts(id, names.slice(i, i + STARTS_AT_ONCE));
        for (const one of found) known.current.set(one.name, one);
        if (gone.current || turn !== reading.current) return;
        setStarts(new Map(known.current));
      }
    },
    [id],
  );

  const read = useCallback(async () => {
    setBusy({ name: null });
    setError(null);
    try {
      const found = sortServices(await api.windowsServices(id));
      if (gone.current) return;
      setList(found);
      // Its failure shows at the next step; the list itself is there.
      void readStarts(found).catch(() => undefined);
    } catch (err) {
      if (!gone.current) setError(problemOf(err));
    } finally {
      if (!gone.current) setBusy(null);
    }
  }, [id, readStarts]);

  useEffect(() => {
    gone.current = false;
    void read();
    return () => {
      gone.current = true;
    };
  }, [read]);

  async function toggle(name: string) {
    openNow.current = openNow.current === name ? null : name;
    setOpen(openNow.current);
    if (!openNow.current) return;
    setDetail(null);
    let found: ServiceDetail | string;
    try {
      found = await api.windowsServiceDetail(id, name);
    } catch (err) {
      found = errorText(err);
    }
    if (openNow.current === name && !gone.current) setDetail(found);
  }

  async function act(service: WindowsService, action: ServiceAction) {
    setBusy({ name: service.name });
    setError(null);
    setMissing([]);
    let problem: Shown | null = null;
    try {
      const dependents = action === "start" ? [] : (await api.windowsServiceDetail(id, service.name)).dependents;
      if (gone.current) return;
      const agreed = await ask(questionText(action, service, dependents, at, t), {
        title: t("winsrv.services"),
        kind: "warning",
        okLabel: t(`winsrv.${action}`),
        cancelLabel: t("common.cancel"),
      });
      // Not after the window was closed or the vault locked meanwhile.
      if (!agreed || gone.current) return setBusy(null);
      const left = await api.windowsServiceAct(id, service.name, action, dependents.map((d) => d.name));
      if (gone.current) return;
      setMissing(left);
    } catch (err) {
      problem = problemOf(err);
    }
    if (gone.current) return;
    // Also after a failure: the state may have changed.
    await read();
    if (problem && !gone.current) setError(problem);
  }

  const { offered, hidden } = useMemo(() => {
    if (withSystem) return { offered: list ?? [], hidden: [] };
    const { installed, system } = splitServices(list ?? [], starts);
    return { offered: installed, hidden: system };
  }, [list, starts, withSystem]);
  const shown = useMemo(() => filterServices(offered, view, filter, starts), [offered, view, filter, starts]);
  /** What the search or the view would find among the hidden ones. */
  const hiddenFound = useMemo(() => filterServices(hidden, view, filter, starts).length, [hidden, view, filter, starts]);
  const attention = useMemo(() => offered.filter((s) => needsLook(s, starts)).length, [offered, starts]);
  const asked = !!list && list.every((s) => starts.has(s.name) || (withSystem && s.state !== "stopped"));

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <input autoComplete="off" spellCheck={false} className={`${input} min-w-0 max-w-72 flex-1`} aria-label={t("winsrv.filter")} placeholder={t("winsrv.filter")} value={filter} onChange={(e) => setFilter(e.target.value)} />
        <select className={select} aria-label={t("winsrv.view")} value={view} onChange={(e) => setView(e.target.value as ServiceView)}>
          {(["all", "attention", "running", "stopped"] as const).map((key) => (
            <option key={key} value={key}>
              {t(`winsrv.view.${key}`)}
            </option>
          ))}
        </select>
        <label className="flex items-center gap-1.5 text-xs text-slate-300">
          <input type="checkbox" className="accent-sky-500" checked={withSystem} onChange={(e) => setWithSystem(e.target.checked)} />
          {t("winsrv.with_system")}
        </label>
        <span role="status" className="mr-auto text-xs text-slate-400">
          {busy && busy.name === null ? (
            t(list ? "winsrv.reading" : ports.rpc ? "winsrv.connecting" : "winsrv.connecting_slow")
          ) : list ? (
            <>
              {t("winsrv.count", { n: offered.length })}
              {hidden.length > 0 && ` · ${t("winsrv.hidden", { n: hidden.length })}`}
              {!asked && ` · ${t("winsrv.reading_starts")}`}
              {attention > 0 && view !== "attention" && (
                <>
                  {" · "}
                  <button type="button" className="text-amber-400 underline-offset-2 hover:underline" onClick={() => setView("attention")}>
                    {t("winsrv.attention", { n: attention })}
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
      {error && <Problem error={error} onLogin={onLogin} />}
      {missing.length > 0 && (
        <p role="alert" className="select-text text-xs text-amber-400">
          {t("winsrv.missing", { list: missing.join(", ") })}
        </p>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto rounded-md border border-slate-800" data-services>
        {list && asked && shown.length === 0 && (
          <p className="px-3 py-6 text-center text-xs text-slate-500">
            {t(offered.length > 0 || withSystem ? "winsrv.no_match" : "winsrv.none_installed")}
            {hiddenFound > 0 && (
              <>
                {" "}
                <button type="button" className="text-sky-400 underline-offset-2 hover:underline" onClick={() => setWithSystem(true)}>
                  {t("winsrv.show_hidden", { n: hiddenFound })}
                </button>
              </>
            )}
          </p>
        )}
        {shown.length > 0 && (
          <table className="w-full table-fixed text-left text-xs">
            <colgroup>
              <col />
              <col className="w-36" />
              <col className="w-44" />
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
                const { name, state } = service;
                const kind = starts.get(name);
                const look = needsLook(service, starts);
                return (
                  <Fragment key={name}>
                    <tr data-service={name} className="border-t border-slate-800 hover:bg-slate-800/40">
                      <td className="py-1.5 pl-3 pr-2">
                        <button type="button" className="flex w-full items-center gap-2 text-left" aria-expanded={open === name} title={`${service.title}\n${name}`} onClick={() => void toggle(name)}>
                          <span aria-hidden className={`h-2 w-2 shrink-0 rounded-full ${look ? "bg-red-500" : STATE_DOT[state]}`} />
                          <span className="truncate text-slate-200">{service.title}</span>
                          {service.title !== name && <span className="max-w-[40%] shrink-0 truncate font-mono text-slate-500">{name}</span>}
                        </button>
                      </td>
                      <td className={look ? "text-red-400" : state === "running" ? "text-slate-300" : "text-slate-400"}>{t(`winsrv.state.${state}`)}</td>
                      <td className="truncate pr-2 text-slate-400">
                        {kind?.start && t(`winsrv.start.${kind.start}`)}
                        {kind?.triggered && ` ${t("winsrv.triggered")}`}
                      </td>
                      <td className="whitespace-nowrap pr-3 text-right">
                        {busy?.name === name ? (
                          <span role="status" className="text-amber-400">
                            {t("winsrv.wait")}
                          </span>
                        ) : state === "stopped" ? (
                          <button type="button" className={small} disabled={busy !== null || kind?.start === "disabled"} title={kind?.start === "disabled" ? t("error.win_disabled") : undefined} onClick={() => void act(service, "start")}>
                            {t("winsrv.start")}
                          </button>
                        ) : (
                          <span className="inline-flex gap-1.5">
                            <button type="button" className={small} disabled={busy !== null || state !== "running"} onClick={() => void act(service, "restart")}>
                              {t("winsrv.restart")}
                            </button>
                            <button type="button" className={small} disabled={busy !== null || state === "starting" || state === "stopping"} onClick={() => void act(service, "stop")}>
                              {t("winsrv.stop")}
                            </button>
                          </span>
                        )}
                      </td>
                    </tr>
                    {open === name && (
                      <tr>
                        <td colSpan={4} className="bg-slate-950/40 px-7 py-2 text-slate-400">
                          {detail === null ? t("winsrv.reading") : typeof detail === "string" ? <span className="whitespace-pre-line text-red-400">{detail}</span> : <Detail service={service} detail={detail} onEvents={() => onEvents(service.title)} />}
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

function Detail({ service, detail, onEvents }: { service: WindowsService; detail: ServiceDetail; onEvents: () => void }) {
  const rows: [string, string][] = [
    [t("winsrv.account"), detail.account],
    [t("winsrv.program"), detail.program],
    ["PID", service.pid ? String(service.pid) : ""],
    // 1077: not started since the server was.
    [t("winsrv.exit_code"), service.state === "stopped" && service.exit_code && service.exit_code !== 1077 ? String(service.exit_code) : ""],
    [t("winsrv.needed_by"), detail.dependents.map((d) => d.title).join(", ")],
  ];
  return (
    <div className="space-y-1.5">
      {detail.description && <p className="select-text">{detail.description}</p>}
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
      <button type="button" className={small} onClick={onEvents}>
        {t("winsrv.its_events")}
      </button>
    </div>
  );
}

const LEVEL_DOT: Record<EventLevel, string> = { critical: "bg-red-600", error: "bg-red-500", warning: "bg-amber-400", information: "bg-slate-500" };
const RANGES = [24, 24 * 7, 24 * 30, null];

type Row = ServerEvent & { at: number };

function Events({ id, shown: visible, filter, onFilter, onLogin }: { id: string; shown: boolean; filter: string; onFilter: (text: string) => void; onLogin: () => void }) {
  const [query, setQuery] = useState<EventQuery>({ log: "system", least: "warning", hours: 24 * 7 });
  const [list, setList] = useState<Row[] | null>(null);
  /** By place in the list; null = there is none. */
  const [texts, setTexts] = useState<ReadonlyMap<number, string | null>>(new Map());
  const [more, setMore] = useState(false);
  const [oldWay, setOldWay] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Shown | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [started, setStarted] = useState(false);
  /** Texts of the first so many events are there. */
  const textsRead = useRef(0);
  /** Counts the questions: answers to an older one are of no use. */
  const turn = useRef(0);
  const date = useMemo(() => new Intl.DateTimeFormat(getLang(), { dateStyle: "short", timeStyle: "medium" }), []);

  const readTexts = useCallback(
    async (to: number, mine: number) => {
      while (textsRead.current < to) {
        const at = textsRead.current;
        const found = await api.windowsEventTexts(id, at, Math.min(TEXTS_AT_ONCE, to - at));
        if (mine !== turn.current) return;
        textsRead.current = at + found.length;
        setTexts((now) => new Map([...now, ...found.map((text, i) => [at + i, text] as const)]));
      }
    },
    [id],
  );

  const read = useCallback(
    async (before: Row[] | null) => {
      const mine = ++turn.current;
      setBusy(true);
      setError(null);
      if (!before) {
        textsRead.current = 0;
        setTexts(new Map());
        setOpen(null);
      }
      try {
        const page = before ? await api.windowsEventsMore(id) : await api.windowsEvents(id, query);
        if (mine !== turn.current) return;
        const from = before?.length ?? 0;
        const rows = [...(before ?? []), ...page.events.map((event, i) => ({ ...event, at: from + i }))];
        setList(rows);
        setMore(page.more);
        setOldWay(page.oldWay);
        setBusy(false);
        await readTexts(rows.length, mine);
      } catch (err) {
        if (mine !== turn.current) return;
        setError(problemOf(err));
        setBusy(false);
      }
    },
    [id, query, readTexts],
  );

  // Read when it is first shown, then only for another question.
  useEffect(() => {
    if (visible) setStarted(true);
  }, [visible]);
  useEffect(() => {
    if (started) void read(null);
  }, [started, read]);
  useEffect(
    () => () => {
      turn.current++;
    },
    [],
  );

  const found = useMemo(() => filterEvents(list ?? [], filter, (event) => texts.get(event.at)), [list, filter, texts]);
  const textOf = (event: Row) => {
    const text = texts.get(event.at);
    return text === undefined ? "…" : (text ?? t("winsrv.no_text"));
  };
  const copied = (event: Row) => `${date.format(new Date(event.time))}  ${event.source}  ${event.id}\n${textOf(event)}`;
  /** Not while texts are still read: the copy would lack them. */
  const canCopy = found.length > 0 && !busy && (error !== null || found.every((event) => texts.has(event.at)));

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <input autoComplete="off" spellCheck={false} className={`${input} min-w-0 max-w-72 flex-1`} aria-label={t("winsrv.event_filter")} placeholder={t("winsrv.event_filter")} value={filter} onChange={(e) => onFilter(e.target.value)} />
        <select className={select} aria-label={t("winsrv.log")} value={query.log} onChange={(e) => setQuery({ ...query, log: e.target.value as EventQuery["log"] })}>
          <option value="system">{t("winsrv.log.system")}</option>
          <option value="application">{t("winsrv.log.application")}</option>
        </select>
        <select className={select} aria-label={t("winsrv.level")} value={query.least} onChange={(e) => setQuery({ ...query, least: e.target.value as EventLevel })}>
          <option value="error">{t("winsrv.least.error")}</option>
          <option value="warning">{t("winsrv.least.warning")}</option>
          <option value="information">{t("winsrv.least.information")}</option>
        </select>
        <select className={select} aria-label={t("winsrv.range")} value={query.hours ?? ""} onChange={(e) => setQuery({ ...query, hours: e.target.value ? Number(e.target.value) : null })}>
          {RANGES.map((hours) => (
            <option key={hours} value={hours ?? ""}>
              {hours === null ? t("winsrv.range.all") : hours === 24 ? t("winsrv.range.day") : t("winsrv.range.days", { n: hours / 24 })}
            </option>
          ))}
        </select>
        <span role="status" className="mr-auto text-xs text-slate-400">
          {busy ? t("winsrv.reading_events") : list && t(filter.trim() ? "winsrv.event_found" : "winsrv.event_count", { n: list.length, found: found.length })}
        </span>
        {canCopy && <CopyButton text={found.map(copied).join("\n\n")} />}
        <button type="button" className={button} disabled={busy} onClick={() => void read(null)}>
          {t("winsrv.refresh")}
        </button>
      </div>
      {error && <Problem error={error} onLogin={onLogin} />}
      {oldWay && list && <p className="text-xs text-slate-500">{t("winsrv.old_way")}</p>}
      <div className="min-h-0 flex-1 overflow-y-auto rounded-md border border-slate-800" data-events>
        {list && !busy && found.length === 0 && <p className="px-3 py-6 text-center text-xs text-slate-500">{t(list.length === 0 ? "winsrv.no_events" : "winsrv.no_event_match")}</p>}
        {found.map((event) => {
          const expanded = open === event.at;
          return (
            <div key={event.at} data-event={event.id} className="border-t border-slate-800 text-xs first:border-t-0">
              <button type="button" aria-expanded={expanded} className="flex w-full items-center gap-3 px-3 py-1.5 text-left hover:bg-slate-800/40" onClick={() => setOpen(expanded ? null : event.at)}>
                <span role="img" aria-label={t(`winsrv.level.${event.level}`)} title={t(`winsrv.level.${event.level}`)} className={`h-2 w-2 shrink-0 rounded-full ${LEVEL_DOT[event.level]}`} />
                <span className="w-32 shrink-0 tabular-nums text-slate-400">{date.format(new Date(event.time))}</span>
                <span className="w-52 shrink-0 truncate text-slate-300" title={event.source}>
                  {event.source}
                </span>
                <span className="w-12 shrink-0 text-right font-mono text-slate-400">{event.id}</span>
                <span className="min-w-0 flex-1 truncate text-slate-200">{textOf(event)}</span>
              </button>
              {expanded && (
                <div className="flex items-start gap-2 bg-slate-950/40 py-2 pl-8 pr-3">
                  <p className="min-w-0 flex-1 select-text whitespace-pre-line break-words text-slate-300">{textOf(event)}</p>
                  <CopyButton text={copied(event)} />
                </div>
              )}
            </div>
          );
        })}
        {list && more && (
          <div className="border-t border-slate-800 p-2 text-center">
            <button type="button" className={small} disabled={busy} onClick={() => void read(list)}>
              {t("winsrv.older")}
            </button>
          </div>
        )}
      </div>
    </>
  );
}
