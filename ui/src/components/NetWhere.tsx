import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api, errorText, type NetCommands, type Tree, type TreeNode } from "../api";
import { canRun } from "../bulkRun";
import { learnKinds, netKind } from "../deviceKind";
import { getLang, t, useLang } from "../i18n";
import { lastDevices, rememberedKinds, startNetRun, stopNetRun, useNet, type NetRun } from "../netRunStore";
import { findPlaces, gaps, macText, NET_KINDS, netKinds, readQuery, type Answer, type DeviceRead, type Place, type Query, type Sighting } from "../netTables";
import { hostsOf } from "../selection";
import { chosenFor, firstScope, keepScope, lastScope, scopeHosts, scopesOf, type Scope } from "../siteScope";
import { danger, Frame, plain, primary, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import NetPlan from "./NetPlan";
import NetAnswers from "./NetAnswers";
import { input } from "./nodeFields";
import { readProblem } from "./PortTable";
import ScopeSelect from "./ScopeSelect";

/** What the window starts with. */
export interface NetWhereStart {
  /** Look for this at once. */
  query?: string;
  /** Devices to read, folders stand for the hosts in them. */
  ids?: string[];
  /** Host it was opened from: only the devices of its place are asked. */
  near?: string | null;
}

interface Props {
  start: NetWhereStart;
  tree: Tree;
  onOpen: (node: TreeNode) => void;
  onPorts: (node: TreeNode) => void;
  onClose: () => void;
}

const PARALLEL = 5;
const time = (ms: number) => new Date(ms).toLocaleTimeString(getLang(), { timeStyle: "short" });

/** Find the switch port a computer is plugged in to. */
export default function NetWhere({ start, tree, onOpen, onPorts, onClose }: Props) {
  useLang();
  const { run, where } = useNet();
  const [query, setQuery] = useState(start.query ?? "");
  const running = !!run?.running;
  const near = start.near ?? null;
  const folder = tree.nodes.find((n) => n.id === near)?.parent;
  const scopes = useMemo(() => scopesOf(tree, netKinds(tree, tree.nodes.filter(canRun), rememberedKinds()).keys(), near), [tree, near]);
  const [scope, setScope] = useState<Scope>(() => (start.ids ? null : firstScope(scopes, near, lastScope(), chosenFor(folder))));
  const changeScope = (next: string | null) => {
    setScope(next);
    keepScope(next, folder);
  };
  // Two sites can use the same addresses: what was read elsewhere does not answer here.
  const inside = useMemo(() => new Set((start.ids ? hostsOf(tree, start.ids) : scopeHosts(tree, scope)).map((h) => h.id)), [tree, scope, start.ids]);
  const reads = useMemo(() => [...where.values()].filter((r) => inside.has(r.id)).sort((a, b) => a.name.localeCompare(b.name, getLang())), [where, inside]);
  const [plan, setPlan] = useState<string[] | null>(running ? null : (start.ids ?? (start.query && reads.length === 0 ? [] : null)));
  const [devices, setDevices] = useState(false);
  const wanted = useMemo(() => readQuery(query, tree.nodes), [query, tree]);
  const answer = useMemo(() => (wanted && reads.length > 0 ? findPlaces(wanted, reads) : null), [wanted, reads]);
  if (plan) return <Plan key={String(scope)} ids={plan} tree={tree} scope={scope} picker={start.ids ? null : <ScopeSelect scopes={scopes} value={scope} onChange={changeScope} />} onClose={() => (start.ids || (start.query && reads.length === 0) ? onClose() : setPlan(null))} onStarted={() => setPlan(null)} />;

  const mine = run?.scope === "where" ? run : null;
  const failed = mine?.rows.filter((r) => r.report && !r.report.tables && r.report.state !== "skipped").length ?? 0;
  const unread = reads.reduce((sum, r) => sum + gaps(r).unread, 0);
  const oldest = Math.min(...reads.map((r) => r.at));
  return (
    <Frame
      title={t("where.title")}
      onClose={onClose}
      footer={
        <>
          <p className="mr-auto text-xs text-slate-500">{running ? t("where.background") : t("where.memory")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      {!start.ids && <ScopeSelect scopes={scopes} value={scope} onChange={changeScope} />}
      <div className="flex gap-2">
        <input autoFocus className={input} type="search" data-where-query placeholder={t("where.placeholder")} aria-label={t("where.placeholder")} value={query} onChange={(e) => setQuery(e.target.value)} />
        <button type="button" data-where-read className={reads.length > 0 || running ? plain : primary} disabled={running} onClick={() => setPlan([])}>{t(reads.length > 0 ? "where.read_again" : "where.read")}</button>
      </div>
      {running && run && <Running run={run} />}
      {mine?.error && <p className="select-text text-xs text-red-400">{mine.error}</p>}
      {(reads.length > 0 || failed > 0) && (
        <button type="button" data-where-devices aria-expanded={devices} className="self-start rounded px-1 text-left text-xs text-slate-400 hover:bg-slate-800" onClick={() => setDevices(!devices)}>
          {devices ? "▾" : "▸"} {t("where.read_devices", { n: reads.length })}
          {reads.length > 0 && ` · ${time(oldest)}`}
          {failed > 0 && <span className="text-red-400"> · {t("where.failed", { n: failed })}</span>}
          {unread > 0 && <span className="text-amber-400"> · {t("ports.unread", { n: unread })}</span>}
        </button>
      )}
      <div className="min-h-0 flex-1 space-y-3 overflow-y-auto" data-where-answer>
        {devices && <Devices reads={reads} run={mine} tree={tree} onPorts={onPorts} />}
        {reads.length === 0 && !running && <p className="text-slate-500">{t("where.intro")}</p>}
        {query.trim() && !wanted && <p className="text-slate-500">{t("where.not_an_address")}</p>}
        {wanted && answer && <Found query={wanted} answer={answer} reads={reads} tree={tree} onOpen={onOpen} onPorts={onPorts} />}
      </div>
    </Frame>
  );
}

function Plan({ ids, tree, scope, picker, onClose, onStarted }: { ids: string[]; tree: Tree; scope: Scope; picker: ReactNode; onClose: () => void; onStarted: () => void }) {
  const [commands, setCommands] = useState<NetCommands[]>([]);
  const { run } = useNet();
  const [error, setError] = useState<string | null>(null);
  useEffect(() => void api.netReadCommands().then(setCommands).catch((err) => setError(errorText(err))), []);
  const hosts = useMemo(() => (ids.length > 0 ? hostsOf(tree, ids) : scopeHosts(tree, scope)).filter(canRun), [tree, ids, scope]);
  const guessed = useMemo(() => netKinds(tree, hosts, rememberedKinds()), [tree, hosts]);
  const without = useMemo(() => {
    const last = new Set(lastDevices());
    const known = ids.length === 0 && hosts.some((h) => last.has(h.id));
    // Of the whole list nothing is chosen by itself.
    return new Set(known || (ids.length === 0 && scope === null) ? hosts.filter((h) => !last.has(h.id)).map((h) => h.id) : []);
  }, [hosts, ids, scope]);
  return (
    <NetPlan
      title={t("where.plan_title")}
      hosts={hosts}
      all={ids.length === 0}
      picker={picker}
      empty={ids.length === 0 && scope === undefined ? t("scope.none_around") : null}
      guessed={guessed}
      kinds={NET_KINDS}
      commandsOf={(kind) => commands.find((c) => c.kind === kind)?.where ?? []}
      without={without}
      note={error ?? t(run?.running ? "ports.busy" : "where.plan_note")}
      go={(n) => t("where.go", { n })}
      onClose={onClose}
      onGo={(chosen, names) => {
        if (run?.running || commands.length === 0) return;
        learnKinds(tree, chosen, netKind);
        void startNetRun(chosen, names, "where", PARALLEL);
        onStarted();
      }}
    />
  );
}

function Running({ run }: { run: NetRun }) {
  const done = run.rows.filter((r) => r.report).length;
  return (
    <div className="flex items-center gap-3 text-xs text-slate-400" data-where-running>
      <span className="shrink-0 tabular-nums">{t("where.reading", { done, n: run.rows.length })}</span>
      <div className="h-1 flex-1 overflow-hidden rounded bg-slate-800" role="progressbar" aria-valuenow={done} aria-valuemax={run.rows.length}>
        <div className="h-full bg-sky-500" style={{ width: `${(100 * done) / Math.max(1, run.rows.length)}%` }} />
      </div>
      <button type="button" className={danger} disabled={run.stopping} onClick={stopNetRun}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>
    </div>
  );
}

function Devices({ reads, run, tree, onPorts }: { reads: DeviceRead[]; run: NetRun | null; tree: Tree; onPorts: (node: TreeNode) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const failed = run?.rows.filter((r) => r.report && !r.report.tables) ?? [];
  return (
    <ul className="rounded-lg border border-slate-800 py-1 text-xs" data-where-list>
      {failed.map((row) => (
        <li key={row.id} className="flex gap-2 px-3 py-1">
          <span className="w-48 shrink-0 truncate">{row.name}</span>
          <span className="min-w-0 select-text whitespace-pre-wrap text-red-400">{readProblem(row.report!)}</span>
        </li>
      ))}
      {reads.map((read) => {
        const { refused, cut, unread } = gaps(read);
        const problem = readProblem(read.report);
        const node = tree.nodes.find((n) => n.id === read.id);
        return (
          <li key={read.id} className="px-3 py-1">
            <div className="flex items-center gap-2">
              <button type="button" aria-expanded={open === read.id} className="flex min-w-0 flex-1 items-center gap-2 text-left" onClick={() => setOpen(open === read.id ? null : read.id)}>
                <span className="w-48 shrink-0 truncate">{open === read.id ? "▾" : "▸"} {read.name}</span>
                <span className="w-40 shrink-0 truncate text-slate-500">{NET_KINDS.find((k) => k.id === read.kind)?.title} · {time(read.at)}</span>
                <span className="truncate text-slate-400">
                  {t("where.counts", { macs: read.report.tables?.macs.length ?? 0, neighbours: read.report.tables?.neighbours.length ?? 0 })}
                  {refused + cut > 0 && <span className="text-amber-400"> · {t("ports.refused_some", { n: refused + cut })}</span>}
                  {unread > 0 && <span className="text-amber-400"> · {t("ports.unread", { n: unread })}</span>}
                  {problem && <span className="text-red-400"> · {problem}</span>}
                </span>
              </button>
              {node && <button type="button" className="rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800" onClick={() => onPorts(node)}>{t("where.ports")}</button>}
            </div>
            {open === read.id && <div className="mt-1"><NetAnswers read={read} /></div>}
          </li>
        );
      })}
    </ul>
  );
}

type Actions = Pick<Props, "tree" | "onOpen" | "onPorts">;

function Found({ query, answer, reads, ...actions }: { query: Query; answer: Answer; reads: DeviceRead[] } & Actions) {
  if (answer.places.length === 0) return <p className="text-amber-300" data-where-none>{t(query.kind === "ip" ? "where.no_arp" : "where.no_mac")}</p>;
  return (
    <>
      {query.kind === "ip" && answer.places.length > 1 && <p className="text-amber-300">{t("where.two_macs")}</p>}
      {query.kind === "part" && <p className="text-xs text-slate-500">{t("where.fits", { n: answer.places.length + answer.more })}</p>}
      {answer.places.map((place) => (
        <PlaceCard key={place.mac} place={place} ip={query.kind === "ip" ? query.ip : null} stale={reads.some((r) => r.report.truncated)} {...actions} />
      ))}
      {answer.more > 0 && <p className="text-xs text-slate-500">{t("where.more", { n: answer.more })}</p>}
    </>
  );
}

/** What to know about the place, the most important first. */
function notes(place: Place, best: Sighting): string[] {
  const list: string[] = [];
  if (place.verdict === "behind") {
    const behind = best.neighbours.find((n) => n.role === "network")!;
    list.push(t("where.behind", { name: behind.device || behind.address || macText(behind.chassis) }));
  }
  if (place.verdict === "likely") list.push(t("where.likely"));
  if (place.verdict === "own") list.push(t("where.own", { name: best.read.name }));
  for (const n of best.neighbours) if (n.role === "phone" || n.role === "ap") list.push(t(`where.by_${n.role}`, { name: n.device || macText(n.chassis) }));
  if (best.others > 0 && place.verdict !== "own") list.push(t(best.others > 3 ? "where.others_many" : "where.others", { n: best.others }));
  return list;
}

function PlaceCard({ place, ip, stale, tree, onOpen, onPorts }: { place: Place; ip: string | null; stale: boolean } & Actions) {
  const { best, mac } = place;
  const nodeById = (id: string) => tree.nodes.find((n) => n.id === id);
  const node = best && nodeById(best.read.id);
  const who = [ip ?? place.ips.join(", "), macText(mac)].filter(Boolean).join(" · ");
  const text = best ? `${who}: ${[best.read.name, best.port, best.vlans.length > 0 && `VLAN ${best.vlans.join(", ")}`, best.description].filter(Boolean).join(" · ")}` : who;
  return (
    <section className="space-y-2 rounded-lg border border-slate-700 p-3" data-where-place={place.verdict}>
      <p className="flex items-center gap-2 text-xs text-slate-400">
        <span className="mr-auto select-text font-mono">{who}</span>
        <CopyButton text={text} />
      </p>
      {best ? (
        <>
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <span className="select-text text-lg font-semibold text-slate-100" data-where-best>
              {best.read.name} <span className="text-slate-500">›</span> <span className="font-mono">{best.port}</span>
            </span>
            {best.vlans.length > 0 && <span className="rounded bg-sky-900/60 px-2 py-0.5 text-xs text-sky-200">VLAN {best.vlans.join(", ")}</span>}
            {best.status && <span className="text-xs text-slate-400">{best.status}</span>}
            {node && (
              <span className="ml-auto flex gap-2 text-xs">
                <button type="button" className={plain} onClick={() => onPorts(node)}>{t("where.ports")}</button>
                <button type="button" className={plain} onClick={() => onOpen(node)}>{t("where.connect")}</button>
              </span>
            )}
          </div>
          {best.description && <p className="select-text text-slate-300">{best.description}</p>}
          {notes(place, best).map((note) => (
            <p key={note} className={`text-xs ${place.verdict === "sure" || place.verdict === "own" ? "text-slate-400" : "text-amber-300"}`}>{note}</p>
          ))}
        </>
      ) : (
        <p className="text-amber-300">{t(place.sightings.length > 0 ? "where.lost" : "where.no_port")}</p>
      )}
      {stale && <p className="text-xs text-amber-300">{t("where.incomplete")}</p>}
      {place.path.length > 1 && (
        <p className="text-xs text-slate-400" data-where-path>
          {t("where.path")}{" "}
          {place.path.map((s, n) => (
            <span key={s.read.id}>
              {n > 0 && " → "}
              <span className="text-slate-200">{s.read.name}</span> <span className="font-mono">{s.port}</span>
            </span>
          ))}
        </p>
      )}
      {place.sightings.length > 0 && (
        <table className="w-full text-left text-xs" data-where-table>
          <thead className="text-slate-500">
            <tr>
              <th className="py-1 font-medium">{t("where.device")}</th>
              <th className="font-medium">{t("ports.port")}</th>
              <th className="font-medium">VLAN</th>
              <th className="font-medium">{t("ports.description")}</th>
              <th className="font-medium">{t("where.what")}</th>
            </tr>
          </thead>
          <tbody>
            {place.sightings.map((s) => (
              <tr key={s.read.id + s.port} className={`border-t border-slate-800 ${s === best ? "text-slate-100" : "text-slate-400"}`}>
                <td className="py-1 pr-2">{s.read.name}</td>
                <td className="pr-2 font-mono">{s.port}</td>
                <td className="pr-2">{s.vlans.join(", ")}</td>
                <td className="max-w-60 truncate pr-2" title={s.description}>{s.description}</td>
                <td>{s.link ? t("where.uplink", { name: s.link.name }) : s.own ? t("where.itself") : s === best ? t(place.verdict === "behind" ? "where.beyond" : place.verdict === "likely" ? "where.maybe" : "where.here") : t("where.with_others", { n: s.others })}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
