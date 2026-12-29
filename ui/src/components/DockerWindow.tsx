import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorText, isAppError, missingLogin, type AppError, type MissingLogin, type Target, type Tree, type TypedLogin } from "../api";
import { filterContainers, hasShell, isUp, LOG_CHOICES, logLines, moodOf, rememberDocker, savedLogView, saveLogView, sortContainers, statusText, type Container, type DockerTab, type Mood } from "../docker";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import ContextMenu from "./ContextMenu";
import Movable from "./Movable";
import PasswordPrompt from "./PasswordPrompt";
import ServerIdentityPrompt, { asksForTrust } from "./ServerIdentityPrompt";
import { input } from "./settingsForm";

export interface DockerStart {
  target: Target;
  /** Name of the host. */
  title: string;
  address: string;
}

interface Props {
  start: DockerStart;
  /** Lines a terminal keeps. */
  scrollback: number;
  /** Open a tab with the log or a shell of a container. */
  onOpen: (container: Container, tab: DockerTab) => void;
  onTree: (tree: Tree) => void;
  onClose: () => void;
}

const DOT: Record<Mood, string> = { good: "bg-emerald-500", bad: "bg-red-500", wait: "bg-amber-400", off: "bg-slate-500" };
const TEXT: Record<Mood, string> = { good: "text-slate-300", bad: "text-red-400", wait: "text-amber-400", off: "text-slate-400" };
const small = "rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800 disabled:opacity-40";

/** The words of the file editor say that a file was not changed. */
function problemText(err: unknown): string {
  return isAppError(err) && err.code === "sudo_wrong_password" ? t("docker.sudo_wrong") : errorText(err);
}

/**
 * Docker containers of one SSH host. Read when it opens and with "Refresh", never by itself.
 * It stays open beside the tabs it opens, so nothing behind it is dimmed or blocked.
 */
export default function DockerWindow({ start, scrollback, onOpen, onTree, onClose }: Props) {
  const { target, title, address } = start;
  /** Names the connection of this window. */
  const [id] = useState(() => crypto.randomUUID());
  const [list, setList] = useState<Container[] | null>(null);
  const [filter, setFilter] = useState("");
  /** What is being done: with the window, or with one container. */
  const [busy, setBusy] = useState<{ id: string | null; what: "connect" | "read" | "open" | "restart" } | null>({ id: null, what: "connect" });
  const [error, setError] = useState<string | null>(null);
  const [asking, setAsking] = useState<MissingLogin | null>(null);
  const [identity, setIdentity] = useState<AppError | null>(null);
  const [trustProblem, setTrustProblem] = useState<string | null>(null);
  /** `offer`: this user may not use Docker. `ask`: sudo wants a password. */
  const [sudo, setSudo] = useState<"offer" | "ask" | null>(null);
  const [asRoot, setAsRoot] = useState(false);
  /** Only a new connection helps. */
  const [lost, setLost] = useState(false);
  const password = useRef<HTMLInputElement>(null);
  const login = useRef<TypedLogin | null>(null);
  const closed = useRef(false);
  const search = useRef<HTMLInputElement>(null);
  const [saved] = useState(savedLogView);
  const [lines, setLines] = useState(String(saved.lines));
  const [times, setTimes] = useState(saved.times);
  const [live, setLive] = useState(saved.live);
  /** The container whose log is about to be opened, and the button for it. */
  const [logOf, setLogOf] = useState<{ container: Container; button: HTMLElement } | null>(null);
  /** A tab was opened from here: the window makes room for it. */
  const [aside, setAside] = useState(false);
  const closeLogMenu = useCallback(() => setLogOf(null), []);

  const show = useCallback(
    (found: Container[]) => {
      setList(sortContainers(found));
      if (target.kind === "node") rememberDocker(target.id);
    },
    [target],
  );

  const failed = useCallback((err: unknown) => {
    const code = isAppError(err) ? err.code : "";
    if (code === "docker_denied") return setSudo("offer");
    setLost(code === "disconnected" || code === "session_not_found" || code === "timed_out" || code === "protocol");
    setError(problemText(err));
  }, []);

  const read = useCallback(async () => {
    setBusy({ id: null, what: "read" });
    setError(null);
    try {
      const found = await api.dockerList(id);
      if (!closed.current) show(found);
    } catch (err) {
      if (!closed.current) failed(err);
    } finally {
      setBusy(null);
    }
  }, [id, show, failed]);

  const connect = useCallback(async () => {
    setBusy({ id: null, what: "connect" });
    setError(null);
    setLost(false);
    setSudo(null);
    setAsRoot(false);
    try {
      await api.dockerOpen(id, target, login.current);
      // Closed during the login: nobody else would end the connection.
      if (closed.current) return void api.dockerClose(id);
      await read();
    } catch (err) {
      if (closed.current) return;
      const missing = missingLogin(err);
      if (missing) setAsking(missing);
      else if (isAppError(err) && asksForTrust(err.code)) setIdentity(err);
      else {
        setError(errorText(err));
        setLost(true);
      }
      setBusy(null);
    }
  }, [id, target, read]);

  useEffect(() => {
    closed.current = false;
    void connect();
    return () => {
      closed.current = true;
      void api.dockerClose(id).catch(() => undefined);
    };
  }, [connect, id]);
  useEffect(() => {
    if (list) search.current?.focus();
    // Only when the list comes for the first time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list === null]);
  // Not from a terminal beside it: Esc belongs to the server there.
  useEscape(ESC.dialog, onClose);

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

  async function withSudo(typed: string | null) {
    setBusy({ id: null, what: "read" });
    setError(null);
    try {
      show(await api.dockerSudo(id, typed));
      setSudo(null);
      setAsRoot(true);
    } catch (err) {
      const code = isAppError(err) ? err.code : "";
      if (code === "sudo_password_needed" || code === "sudo_wrong_password") setSudo("ask");
      if (code !== "sudo_password_needed") setError(problemText(err));
      if (code === "docker_sudo_denied") setSudo(null);
    } finally {
      setBusy(null);
    }
  }

  async function open(container: Container, count: string | null) {
    const shell = count === null;
    setLogOf(null);
    setBusy({ id: container.id, what: "open" });
    setError(null);
    try {
      const tab = await api.dockerPrepare(id, container.id, shell);
      if (closed.current) return;
      setAside(true);
      if (shell) return onOpen(container, tab);
      const view = { lines: logLines(count, scrollback), times, live };
      setLines(String(view.lines));
      saveLogView(view);
      onOpen(container, { ...tab, ...view });
    } catch (err) {
      failed(err);
    } finally {
      setBusy(null);
    }
  }

  async function restart(container: Container) {
    const begin = !isUp(container);
    const ok = await ask(t(begin ? "docker.start_confirm" : "docker.restart_confirm", { name: container.name, host: title, address }), {
      title: "Docker",
      kind: "warning",
      okLabel: t(begin ? "docker.start" : "docker.restart"),
      cancelLabel: t("common.cancel"),
    });
    if (!ok || closed.current) return;
    setBusy({ id: container.id, what: "restart" });
    setError(null);
    let problem: unknown = null;
    try {
      await api.dockerRestart(id, container.id, begin);
    } catch (err) {
      problem = err;
    }
    if (closed.current) return;
    // Also after a failure: the state may have changed.
    await read();
    if (problem && !closed.current) failed(problem);
  }

  const shown = useMemo(() => filterContainers(list ?? [], filter), [list, filter]);
  const bad = useMemo(() => (list ?? []).filter((container) => moodOf(container) === "bad").length, [list]);

  return (
    <>
    <div className={`pointer-events-none fixed inset-0 z-40 flex justify-center ${aside ? "items-start pt-12" : "items-center"}`}>
      <Movable role="dialog" data-over-native data-docker aria-label={t("docker.title", { host: title })} className={`pointer-events-auto flex ${aside ? "max-h-[45vh]" : "max-h-[90vh]"} min-h-72 w-[60rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-600 bg-slate-900 p-5 text-sm shadow-2xl`}>
        <h2 className="flex items-baseline gap-2 text-base font-semibold">
          <span className="truncate">{t("docker.title", { host: title })}</span>
          {address !== title && <span className="shrink-0 font-mono text-xs font-normal text-slate-500">{address}</span>}
          {asRoot && <span className="shrink-0 text-xs font-normal text-amber-400">{t("docker.as_root")}</span>}
        </h2>
        <div className="flex items-center gap-3">
          <input ref={search} autoComplete="off" spellCheck={false} className={`${input} min-w-0 max-w-80 flex-1`} aria-label={t("docker.filter")} placeholder={t("docker.filter")} value={filter} onChange={(e) => setFilter(e.target.value)} />
          <span role="status" className="mr-auto text-xs text-slate-400">
            {busy && busy.id === null ? t(busy.what === "connect" ? "docker.connecting" : "docker.reading") : list && (bad > 0 ? t("docker.count_bad", { n: list.length, bad }) : t("docker.count", { n: list.length }))}
          </span>
          <button type="button" className="shrink-0 rounded-md border border-slate-700 px-3 py-1 text-xs hover:bg-slate-800 disabled:opacity-40" disabled={busy !== null || asking !== null || identity !== null} onClick={() => void (lost ? connect() : read())}>
            {t(lost ? "docker.reconnect" : "docker.refresh")}
          </button>
        </div>
        {error && <p role="alert" className="select-text whitespace-pre-line break-words text-xs text-red-400">{error}</p>}
        {sudo && (
          <form
            className="flex flex-wrap items-center gap-2 rounded-md bg-slate-800/60 px-3 py-2 text-xs text-slate-300"
            onSubmit={(e) => {
              e.preventDefault();
              const typed = sudo === "ask" ? (password.current?.value ?? "") : null;
              if (typed === "") return;
              if (password.current) password.current.value = "";
              void withSudo(typed);
            }}
          >
            {sudo === "ask" ? (
              <>
                <label className="flex items-center gap-2">
                  {t("fileedit.sudo_password")}
                  <input ref={password} autoFocus type="password" autoComplete="off" className="w-56 rounded bg-slate-950 px-2 py-1 outline-none ring-1 ring-slate-700 focus:ring-sky-500" />
                </label>
                <span className="mr-auto text-slate-500">{t("docker.sudo_hint")}</span>
              </>
            ) : (
              <span className="mr-auto">{t("docker.sudo_offer")}</span>
            )}
            <button type="submit" className={small} disabled={busy !== null}>
              {t("docker.sudo_try")}
            </button>
          </form>
        )}
        <div className={`relative ${asking ? "min-h-64" : "min-h-40"} flex-1 overflow-y-auto rounded-md border border-slate-800`} data-docker-list>
          {list && shown.length === 0 && <p className="px-3 py-6 text-center text-xs text-slate-500">{t(list.length === 0 ? "docker.none" : "docker.no_match")}</p>}
          {shown.length > 0 && (
            <table className="w-full table-fixed text-left text-xs">
              <colgroup>
                <col className="w-[23%]" />
                <col />
                <col className="w-[18%]" />
                <col className="w-64" />
              </colgroup>
              <thead className="sticky top-0 z-10 bg-slate-900 text-slate-400">
                <tr>
                  <th className="py-1.5 pl-3 font-normal">{t("docker.name")}</th>
                  <th className="font-normal">{t("docker.status")}</th>
                  <th className="font-normal">{t("docker.image")}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {shown.map((container) => {
                  const mood = moodOf(container);
                  const own = busy?.id === container.id ? busy.what : null;
                  const up = isUp(container);
                  return (
                    <tr key={container.id} data-container={container.name} className="border-t border-slate-800 hover:bg-slate-800/40">
                      <td className="py-1.5 pl-3 pr-2">
                        <span className="flex items-center gap-2">
                          <span aria-hidden className={`h-2 w-2 shrink-0 rounded-full ${DOT[mood]}`} />
                          <span className="select-text truncate text-slate-200" title={`${container.name}\n${container.id.slice(0, 12)}`}>{container.name}</span>
                        </span>
                      </td>
                      <td className={`truncate pr-2 ${TEXT[mood]}`} title={container.text}>{statusText(container, t)}</td>
                      <td className="select-text truncate pr-2 text-slate-400" title={container.image}>{container.image}</td>
                      <td className="whitespace-nowrap pr-3 text-right">
                        {own === "restart" ? (
                          <span role="status" className="text-amber-400">{t("docker.restarting")}</span>
                        ) : (
                          <span className="inline-flex gap-1.5">
                            <button type="button" className={small} disabled={busy !== null} aria-haspopup="dialog" aria-expanded={logOf?.container.id === container.id} onClick={({ currentTarget: button }) => setLogOf((now) => (now?.container.id === container.id ? null : { container, button }))}>
                              {t("docker.log")}
                            </button>
                            <button type="button" className={small} disabled={busy !== null || !hasShell(container)} title={hasShell(container) ? undefined : t("docker.shell_needs_running")} onClick={() => void open(container, null)}>
                              {t("docker.shell")}
                            </button>
                            <button type="button" className={`${small} min-w-28`} disabled={busy !== null} onClick={() => void restart(container)}>
                              {t(up ? "docker.restart" : "docker.start")}
                            </button>
                          </span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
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
        </div>
        <div className="flex items-center justify-end gap-4">
          <p className="mr-auto text-xs text-slate-500">{t("docker.hint")}</p>
          <button type="button" className="rounded-md px-3 py-1.5 hover:bg-slate-800" onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
    {logOf && (
      <ContextMenu x={logOf.button.getBoundingClientRect().left} y={logOf.button.getBoundingClientRect().bottom + 4} anchor={logOf.button} onClose={closeLogMenu}>
        <form
          className="flex w-64 flex-col gap-2.5 px-3 py-2 text-xs"
          aria-label={t("docker.lines")}
          data-log-menu
          onSubmit={(e) => {
            e.preventDefault();
            void open(logOf.container, lines);
          }}
        >
          <span className="font-semibold text-slate-300">{t("docker.lines")}</span>
          <span className="flex gap-1.5">
            {LOG_CHOICES.filter((count) => count <= scrollback).map((count) => (
              <button key={count} type="button" className={`${small} flex-1`} onClick={() => void open(logOf.container, String(count))}>
                {count}
              </button>
            ))}
          </span>
          <span className="flex gap-1.5" title={t("docker.lines_hint", { n: scrollback })}>
            <input autoFocus type="number" min={1} max={scrollback} className={`${input} min-w-0 flex-1`} aria-label={t("docker.lines_own")} data-log-lines value={lines} onFocus={(e) => e.target.select()} onChange={(e) => setLines(e.target.value)} />
            <button type="submit" className="rounded bg-sky-600 px-3 font-medium text-white hover:bg-sky-500">{t("docker.log_open")}</button>
          </span>
          <label className="flex items-center gap-2 text-slate-300" title={t("docker.live_hint")}>
            <input type="checkbox" data-log-live checked={live} onChange={(e) => setLive(e.target.checked)} />
            {t("docker.live")}
          </label>
          <label className="flex items-center gap-2 text-slate-300" title={t("docker.times_hint")}>
            <input type="checkbox" data-log-times checked={times} onChange={(e) => setTimes(e.target.checked)} />
            {t("docker.times")}
          </label>
        </form>
      </ContextMenu>
    )}
    {identity && (
      <div data-over-native className="fixed inset-0 z-50">
        <ServerIdentityPrompt error={identity} problem={trustProblem} onTrust={() => void trust()} onCancel={onClose} />
      </div>
    )}
    </>
  );
}
