import { useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type Tree } from "../api";
import { ChromeIcon, IconButton } from "../chromeIcons";
import { FOUND_TEXT } from "../colors";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { fold } from "../search";
import { groupLogs, isRecording, nextHit, ownerGroup, segments, type DeviceLogs, type LogFile, type LogLine, type LogOwner, type LogSearch } from "../sessionLogs";
import { formatSize } from "../transferRate";
import Movable from "./Movable";
import { input } from "./settingsForm";

interface Props {
  /** Show the logs of this host first. */
  owner: LogOwner | null;
  tree: Tree;
  /** Files the open tabs are writing. */
  recording: string[];
  onClose: () => void;
}

/** Lines of a log shown at once. */
const PAGE = 2000;
/** Lines kept above a line that is jumped to. */
const ABOVE = 200;
const MIN_QUERY = 2;
const TYPING_MS = 300;

const plain = "shrink-0 rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-40";
const more = "block w-full py-1.5 text-center text-xs text-sky-300 hover:bg-slate-800/60";

function useSettled(value: string): string {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), TYPING_MS);
    return () => window.clearTimeout(timer);
  }, [value]);
  return settled;
}

function LineText({ line }: { line: LogLine }) {
  return segments(line.text, line.hits).map((part, i) =>
    part.hit ? (
      <mark key={i} className={FOUND_TEXT}>
        {part.text}
      </mark>
    ) : (
      part.text
    ),
  );
}

/** Which file of a long session it is, and that it may be deleted by the limits. */
function Marks({ file }: { file: LogFile }) {
  return (
    <>
      {file.part > 1 && <span className="shrink-0 text-xs text-slate-400">{t("logs.part", { n: file.part })}</span>}
      {file.auto && (
        <span className="shrink-0 rounded border border-slate-700 px-1 text-[11px] text-slate-400" title={t("logs.auto.hint")}>
          {t("logs.auto")}
        </span>
      )}
    </>
  );
}

/** The SSH session logs by host, with a search in all of them or in one. */
export default function SessionLogs({ owner, tree, recording, onClose }: Props) {
  useLang();
  const [logs, setLogs] = useState<{ dir: string; files: LogFile[] } | null>(null);
  /** Key of the group, null = all; undefined = nothing chosen yet, that of `owner`. */
  const [chosen, setChosen] = useState<string | null | undefined>(undefined);
  const [hostQuery, setHostQuery] = useState("");
  const [typed, setTyped] = useState("");
  const [open, setOpen] = useState<{ file: LogFile; line: number | null } | null>(null);
  const [found, setFound] = useState<{ scope: string; result: LogSearch } | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Counts "refresh". */
  const [round, setRound] = useState(0);
  const field = useRef<HTMLInputElement>(null);

  // Esc and the cross: from a log back to the list first.
  useLayer(ESC.dialog, () => (open ? setOpen(null) : onClose()));

  useEffect(() => {
    let stale = false;
    api
      .sessionLogList()
      .then((list) => !stale && setLogs(list))
      .catch((err) => !stale && setError(errorText(err)));
    return () => {
      stale = true;
    };
  }, [round]);
  useEffect(() => () => void api.sessionLogSearchStop().catch(() => undefined), []);

  const settled = useSettled(typed).trim();
  const query = settled.length >= MIN_QUERY ? settled : "";
  const groups = useMemo(() => groupLogs(logs?.files ?? [], tree.nodes), [logs, tree]);
  const first = useMemo(() => owner && ownerGroup(owner, tree.nodes, groups), [owner, tree, groups]);
  const host = chosen === undefined ? first : chosen;
  const group = groups.find((g) => g.key === host);
  const files = useMemo(() => (host === null ? (logs?.files ?? []) : (group?.files ?? [])), [logs, host, group]);
  /** Name of its device for every log. */
  const names = useMemo(() => new Map(groups.flatMap((g) => g.files.map((f) => [f.name, g.names.join(", ") || g.address]))), [groups]);

  // Coming back from a log shows the same results again without a new search.
  const scope = JSON.stringify([query, host, round, files.length]);
  const listing = !open;
  useEffect(() => {
    if (!listing || !query || !logs || found?.scope === scope) return;
    let stale = false;
    setError(null);
    api
      .sessionLogSearch(files.map((f) => f.name), query)
      .then((result) => !stale && setFound({ scope, result }))
      .catch((err) => !stale && setError(errorText(err)));
    return () => {
      stale = true;
      void api.sessionLogSearchStop().catch(() => undefined);
    };
  }, [listing, query, logs, scope, files, found]);
  const result = found?.scope === scope ? found.result : null;

  function choose(next: string | null) {
    setChosen(next);
    setOpen(null);
  }

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("logs.title")} data-session-logs className="flex h-[86vh] w-[min(72rem,94vw)] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <div className="flex shrink-0 items-center gap-3">
          <h2 className="mr-auto shrink-0 text-base font-semibold">{t("logs.title")}</h2>
          <input
            ref={field}
            autoFocus
            type="search"
            className={`${input} max-w-96`}
            placeholder={t(open ? "logs.search_one" : host === null ? "logs.search_all" : "logs.search_host")}
            aria-label={t(open ? "logs.search_one" : host === null ? "logs.search_all" : "logs.search_host")}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
          />
          <IconButton icon="refresh" label={t("logs.refresh")} onClick={() => setRound((n) => n + 1)} />
        </div>
        {error && (
          <p role="alert" className="shrink-0 select-text break-words text-red-400">
            {error}
          </p>
        )}
        <div className="flex min-h-0 flex-1 gap-3">
          <Hosts groups={groups} total={logs?.files.length ?? 0} host={host} query={hostQuery} onQuery={setHostQuery} onChoose={choose} />
          <div className="flex min-w-0 flex-1 flex-col rounded-lg border border-slate-800">
            {open ? (
              <LogView
                key={open.file.name}
                file={open.file}
                title={names.get(open.file.name) ?? open.file.host}
                start={open.line}
                query={query}
                round={round}
                field={field}
                recording={isRecording(open.file, recording)}
                onBack={() => setOpen(null)}
              />
            ) : !logs ? (
              !error && <p className="p-3 text-slate-500">{t("app.loading")}</p>
            ) : files.length === 0 ? (
              <p className="p-3 text-slate-400">{t(host === null ? "logs.none" : "logs.none_host")}</p>
            ) : query ? (
              <Results files={files} names={names} result={result} onOpen={(file, line) => setOpen({ file, line })} />
            ) : (
              <ul className="min-h-0 flex-1 overflow-y-auto" data-logs>
                {files.map((file) => (
                  <li key={file.name} className="border-b border-slate-800/60 [content-visibility:auto]">
                    <button type="button" className="flex w-full items-center gap-4 px-3 py-1.5 text-left hover:bg-slate-800/60" onClick={() => setOpen({ file, line: null })}>
                      <span className="w-40 shrink-0 whitespace-nowrap tabular-nums">{file.started}</span>
                      <span className="min-w-0 flex-1 truncate text-slate-300">{host === null && names.get(file.name)}</span>
                      <Marks file={file} />
                      {isRecording(file, recording) ? (
                        <span className="shrink-0 text-xs text-red-400">● {t("logs.recording")}</span>
                      ) : (
                        <span className="shrink-0 text-xs tabular-nums text-slate-500">{formatSize(file.size)}</span>
                      )}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <span className="min-w-0 flex-1 truncate text-xs text-slate-500" title={logs?.dir}>
            {logs && t("logs.folder", { path: logs.dir })}
          </span>
          <button type="button" className={plain} onClick={() => void api.sessionLogOpenFolder((open?.file ?? group?.files[0])?.name ?? null).catch((err) => setError(errorText(err)))}>
            {t("logs.open_folder")}
          </button>
          <button type="button" className={plain} onClick={onClose}>
            {t("common.close")}
          </button>
        </div>
      </Movable>
    </div>
  );
}

interface HostsProps {
  groups: DeviceLogs[];
  total: number;
  host: string | null;
  query: string;
  onQuery: (query: string) => void;
  onChoose: (host: string | null) => void;
}

function Hosts({ groups, total, host, query, onQuery, onChoose }: HostsProps) {
  const wanted = fold(useDeferredValue(query).trim());
  const shown = groups.filter((g) => !wanted || fold(`${g.names.join(" ")} ${g.address}`).includes(wanted));
  const row = (key: string | null, label: string, address: string | null, count: number) => (
    <li key={key ?? ""}>
      <button
        type="button"
        aria-pressed={host === key}
        title={address ? `${label} · ${address}` : label}
        className={`flex w-full items-center gap-2 rounded-md px-2 py-1 text-left ${host === key ? "bg-sky-900/60 text-sky-200" : "hover:bg-slate-800"}`}
        onClick={() => onChoose(key)}
      >
        <span className="min-w-0 flex-1">
          <span className="block truncate">{label}</span>
          {address && <span className="block truncate font-mono text-[11px] text-slate-500">{address}</span>}
        </span>
        <span className="shrink-0 text-xs tabular-nums text-slate-500">{count}</span>
      </button>
    </li>
  );
  return (
    <nav aria-label={t("logs.hosts")} className="flex w-56 shrink-0 flex-col gap-2">
      <input type="search" className={`${input} py-1 text-xs`} placeholder={t("logs.find_host")} aria-label={t("logs.find_host")} value={query} onChange={(e) => onQuery(e.target.value)} />
      <ul className="min-h-0 flex-1 space-y-0.5 overflow-y-auto" data-log-hosts>
        {!wanted && row(null, t("logs.all_hosts"), null, total)}
        {shown.map((g) => row(g.key, g.names.join(", ") || g.address, g.names.length > 0 ? g.address : null, g.files.length))}
      </ul>
    </nav>
  );
}

interface ResultsProps {
  files: LogFile[];
  names: Map<string, string>;
  /** Null while searching. */
  result: LogSearch | null;
  onOpen: (file: LogFile, line: number) => void;
}

function Results({ files, names, result, onOpen }: ResultsProps) {
  if (!result) return <p className="p-3 text-slate-500">{t("logs.searching")}</p>;
  const byName = new Map(files.map((f) => [f.name, f]));
  const lines = result.files.reduce((n, f) => n + f.lines.length, 0);
  const partial = result.truncated || result.files.some((f) => f.more);
  return (
    <>
      <p role="status" className="shrink-0 border-b border-slate-800 px-3 py-1.5 text-xs text-slate-400">
        {lines === 0 ? t("logs.no_match") : t("logs.matches", { lines: `${lines}${partial ? "+" : ""}`, logs: `${result.files.length}${result.truncated ? "+" : ""}` })}
        {result.truncated && <span className="ml-2 text-amber-400">{t("logs.truncated")}</span>}
        {result.unreadable.length > 0 && (
          <span className="ml-2 text-amber-400" title={result.unreadable.join("\n")}>
            {t("logs.unreadable", { n: result.unreadable.length })}
          </span>
        )}
      </p>
      <ul className="min-h-0 flex-1 overflow-y-auto" data-log-results>
        {result.files.map((hit) => {
          const file = byName.get(hit.name);
          if (!file) return null;
          return (
            <li key={hit.name} className="border-b border-slate-800 py-1.5 [content-visibility:auto]">
              <p className="flex gap-3 px-3 pb-1 text-xs">
                <span className="truncate font-semibold text-slate-200">{names.get(file.name) ?? file.host}</span>
                <span className="shrink-0 tabular-nums text-slate-500">{file.started}</span>
                <Marks file={file} />
              </p>
              {hit.lines.map((line) => (
                <button key={line.number} type="button" className="flex w-full gap-3 px-3 py-0.5 text-left font-mono text-xs text-slate-300 hover:bg-slate-800/60" onClick={() => onOpen(file, line.number)}>
                  <span className="w-12 shrink-0 text-right tabular-nums text-slate-500">{line.number}</span>
                  <span className="truncate whitespace-pre">
                    <LineText line={line} />
                  </span>
                </button>
              ))}
              {hit.more && (
                <button type="button" className="px-3 pl-[4.5rem] text-xs text-sky-300 hover:underline" onClick={() => onOpen(file, hit.lines[0]!.number)}>
                  {t("logs.more_in_log")}
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </>
  );
}

interface LogViewProps {
  file: LogFile;
  title: string;
  /** Line to show first. */
  start: number | null;
  query: string;
  round: number;
  /** The search field: Enter goes to the next hit. */
  field: React.RefObject<HTMLInputElement | null>;
  recording: boolean;
  onBack: () => void;
}

function LogView({ file, title, start, query, round, field, recording, onBack }: LogViewProps) {
  const [line, setLine] = useState(start);
  const [from, setFrom] = useState(Math.max(1, (start ?? 1) - ABOVE));
  const [page, setPage] = useState<{ from: number; total: number; lines: LogLine[] } | null>(null);
  const [hits, setHits] = useState<{ lines: number[]; more: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let stale = false;
    api
      .sessionLogRead(file.name, from, PAGE, query)
      .then((read) => {
        if (stale) return;
        setPage({ from, ...read });
        setError(null);
      })
      .catch((err) => !stale && setError(errorText(err)));
    return () => {
      stale = true;
    };
  }, [file.name, from, query, round]);

  /** Read another part of the log if the line is not in this one. */
  function jump(to: number) {
    setLine(to);
    if (to < from || to >= from + PAGE) setFrom(Math.max(1, to - ABOVE));
  }

  const current = useRef({ line, jump });
  current.current = { line, jump };
  useEffect(() => {
    setHits(null);
    if (!query) return;
    let stale = false;
    api
      .sessionLogSearch([file.name], query)
      .then((result) => {
        if (stale) return;
        const found = result.files[0];
        const lines = found?.lines.map((l) => l.number) ?? [];
        setHits({ lines, more: found?.more ?? false });
        if (current.current.line === null && lines[0]) current.current.jump(lines[0]);
      })
      .catch((err) => !stale && setError(errorText(err)));
    return () => {
      stale = true;
    };
  }, [file.name, query, round]);

  useEffect(() => {
    if (line !== null) box.current?.querySelector(`[data-line="${line}"]`)?.scrollIntoView({ block: "center" });
  }, [line, page?.from]);

  const step = (by: 1 | -1) => {
    const next = hits && nextHit(hits.lines, line, by);
    if (next) jump(next);
  };
  const stepRef = useRef(step);
  stepRef.current = step;
  useEffect(() => {
    const el = field.current;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Enter" || e.isComposing) return;
      e.preventDefault();
      stepRef.current(e.shiftKey ? -1 : 1);
    };
    el?.addEventListener("keydown", onKey);
    return () => el?.removeEventListener("keydown", onKey);
  }, [field]);

  const last = page ? page.from + page.lines.length - 1 : 0;
  const at = hits && line !== null ? hits.lines.indexOf(line) + 1 : 0;
  return (
    <>
      <div className="flex shrink-0 items-center gap-2 border-b border-slate-800 px-2 py-1.5">
        <button type="button" className="flex items-center gap-1 rounded-md px-2 py-1 hover:bg-slate-800" onClick={onBack}>
          <ChromeIcon name="left" size={14} />
          {t("common.back")}
        </button>
        <span className="truncate font-semibold">{title}</span>
        <span className="shrink-0 tabular-nums text-slate-500">{file.started}</span>
        <Marks file={file} />
        {recording && <span className="shrink-0 text-xs text-red-400">● {t("logs.recording")}</span>}
        <span className="ml-auto shrink-0 text-xs tabular-nums text-slate-500" role="status">
          {hits ? (hits.lines.length === 0 ? t("logs.no_match") : t("logs.hit", { at: at || "–", n: `${hits.lines.length}${hits.more ? "+" : ""}` })) : page && t("logs.lines", { n: page.total })}
        </span>
        {hits && hits.lines.length > 0 && (
          <>
            <button type="button" className="rounded px-1.5 py-0.5 hover:bg-slate-800" title={`${t("logs.previous")} (Shift+Enter)`} aria-label={t("logs.previous")} onClick={() => step(-1)}>
              ↑
            </button>
            <button type="button" className="rounded px-1.5 py-0.5 hover:bg-slate-800" title={`${t("logs.next")} (Enter)`} aria-label={t("logs.next")} onClick={() => step(1)}>
              ↓
            </button>
          </>
        )}
      </div>
      {error && <p className="select-text p-3 text-red-400">{error}</p>}
      <div ref={box} tabIndex={0} aria-label={file.name} className="min-h-0 flex-1 overflow-auto bg-slate-950 py-1 font-mono text-xs outline-none" data-log-text>
        {page && page.total === 0 && <p className="px-3 font-sans text-slate-500">{t("logs.empty")}</p>}
        {page && page.from > 1 && (
          <button type="button" className={more} onClick={() => jump(page.from - 1)}>
            {t("logs.earlier")}
          </button>
        )}
        <div className="w-max min-w-full">
          {page?.lines.map((l) => (
            <div key={l.number} data-line={l.number} className={`flex gap-3 px-3 ${l.number === line ? "bg-sky-900/60" : ""}`}>
              <span className="w-12 shrink-0 select-none text-right tabular-nums text-slate-500">{l.number}</span>
              <span className="select-text whitespace-pre text-slate-200">{l.text ? <LineText line={l} /> : " "}</span>
            </div>
          ))}
        </div>
        {page && last < page.total && (
          <button type="button" className={more} onClick={() => jump(last + 1)}>
            {t("logs.later")}
          </button>
        )}
      </div>
    </>
  );
}
