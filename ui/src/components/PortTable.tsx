import { useEffect, useMemo, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, errorText, type NetCommands, type NetKind, type NetNeighbour, type NetReport, type PlannedHost, type Tree, type TreeNode } from "../api";
import { canRun, toCsv } from "../bulkRun";
import { ChromeIcon, IconButton } from "../chromeIcons";
import { learnKinds, netKind } from "../deviceKind";
import { getLang, t, useLang } from "../i18n";
import { rememberedKinds, startNetRun, stopNetRun, useNet } from "../netRunStore";
import { gaps, macText, NET_KINDS, netKinds, nodeOf, PORT_FILTERS, portFits, portRows, type DeviceRead, type PortFilter, type PortRow, worstError } from "../netTables";
import { fold } from "../search";
import { Frame, plain, PROBLEMS, quiet } from "./BulkCommand";
import NetAnswers from "./NetAnswers";
import { input } from "./nodeFields";

interface Props {
  /** The device; null = the tab has none in the list. */
  node: TreeNode | null;
  tree: Tree;
  onOpen: (node: TreeNode) => void;
  onWhere: (query: string) => void;
}

const chip = "rounded-full border px-2 py-0.5 text-xs";
const chipOn = "border-sky-500 bg-sky-900/60 text-sky-200";

/** Why a device gave no tables, in one line. */
export function readProblem(report: NetReport): string | null {
  if (report.error) return errorText(report.error);
  if (report.state === "question") return t("run.question", { text: report.question ?? "" });
  if (report.state === "no_prompt") return t("run.no_prompt");
  if (report.state !== "done") return t(`run.state_${report.state}`);
  return report.truncated ? t("where.too_long") : null;
}

/** The last reading of a device, of either kind; the newer one wins. */
export function useLastRead(id: string | undefined): DeviceRead | null {
  const net = useNet();
  const [a, b] = [net.ports.get(id ?? ""), net.where.get(id ?? "")];
  return (a && b ? (a.at >= b.at ? a : b) : (a ?? b)) ?? null;
}

/** Beside a terminal: the ports of the device in the active tab. */
export function PortPanel({ onClose, ...props }: Props & { onClose: () => void }) {
  return (
    <div className="flex h-full flex-col gap-2 p-3 text-sm" data-port-panel>
      <div className="flex items-center gap-2">
        <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{t("ports.title")}{props.node && <span className="font-normal text-slate-400"> · {props.node.name}</span>}</h2>
        <IconButton icon="close" label={t("common.close")} onClick={onClose} />
      </div>
      <PortTable key={props.node?.id} {...props} />
    </div>
  );
}

/** The same in a window of its own. */
export function PortWindow({ onClose, ...props }: Props & { onClose: () => void }) {
  return (
    <Frame title={`${t("ports.title")} · ${props.node?.name ?? ""}`} onClose={onClose} footer={<button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>}>
      <PortTable key={props.node?.id} {...props} />
    </Frame>
  );
}

function PortTable({ node, tree, onOpen, onWhere }: Props) {
  useLang();
  const { run } = useNet();
  const read = useLastRead(node?.id);
  const [again, setAgain] = useState(false);
  if (!node || !canRun(node)) return <p className="text-xs text-slate-500">{t("ports.only_ssh")}</p>;
  const row = run?.scope === "ports" ? run.rows.find((r) => r.id === node.id) : undefined;
  if (run?.running && row) {
    return (
      <div className="flex items-center gap-3 text-xs text-slate-400">
        <span className="h-2 w-2 animate-pulse rounded-full bg-sky-400" />
        <span className="mr-auto">{t("ports.reading")}</span>
        <button type="button" className={plain} disabled={run.stopping} onClick={stopNetRun}>{t(run.stopping ? "run.stopping" : "run.stop")}</button>
      </div>
    );
  }
  if (!read || again) {
    const failed = row?.report && !row.report.tables ? readProblem(row.report) : null;
    return <Ask node={node} tree={tree} failed={failed ?? (row ? (run?.error ?? null) : null)} onStarted={() => setAgain(false)} onCancel={read ? () => setAgain(false) : null} />;
  }
  return <Ports read={read} node={node} tree={tree} onOpen={onOpen} onWhere={onWhere} onAgain={() => setAgain(true)} />;
}

/** The commands, before they are sent. */
function Ask({ node, tree, failed, onStarted, onCancel }: { node: TreeNode; tree: Tree; failed: string | null; onStarted: () => void; onCancel: (() => void) | null }) {
  const [commands, setCommands] = useState<NetCommands[]>([]);
  const [plan, setPlan] = useState<PlannedHost | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [chosen, setChosen] = useState<NetKind | null>(null);
  const guessed = useMemo(() => netKinds(tree, [node], rememberedKinds()).get(node.id) ?? null, [tree, node]);
  const kind = chosen ?? guessed;
  useEffect(() => {
    let gone = false;
    Promise.all([api.netReadCommands(), api.bulkRunPlan([node.id])])
      .then(([list, [planned]]) => {
        if (gone) return;
        setCommands(list);
        setPlan(planned ?? null);
      })
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [node.id]);
  const { run } = useNet();
  const lines = commands.find((c) => c.kind === kind)?.ports ?? [];
  const problem = plan?.problem ? t(PROBLEMS.has(plan.problem) ? `run.problem_${plan.problem}` : "run.problem_other") : null;
  const go = () => {
    if (!plan || !kind) return;
    const { id, host, port, username } = plan;
    learnKinds(tree, [{ id, host, kind }], netKind);
    void startNetRun([{ id, host, port, username, kind }], new Map([[id, node.name]]), "ports", 1);
    onStarted();
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto text-xs" data-port-ask>
      {failed && <p className="select-text whitespace-pre-wrap text-red-400">{failed}</p>}
      {(error || problem) && <p className="select-text text-amber-400">{error ?? problem}</p>}
      <label className="flex items-center gap-2 text-slate-400">
        {t("ports.kind")}
        <select className={`${input} py-1 text-xs`} aria-label={t("ports.kind")} value={kind ?? ""} onChange={(e) => setChosen(e.target.value as NetKind)}>
          {!kind && <option value="">{t("config.choose_kind")}</option>}
          {NET_KINDS.map(({ id, title }) => (
            <option key={id} value={id}>{title}</option>
          ))}
        </select>
      </label>
      {lines.length > 0 && (
        <>
          <p className="text-slate-500">{t("ports.sent")}</p>
          <ul className="space-y-1" data-port-commands>
            {lines.map((line) => (
              <li key={line}><code className="rounded bg-slate-800 px-1 text-slate-300">{line}</code></li>
            ))}
          </ul>
        </>
      )}
      <div className="flex items-center gap-2">
        <button type="button" data-port-go className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40" disabled={!kind || !plan || !!problem || lines.length === 0 || !!run?.running} onClick={(e) => e.detail <= 1 && go()}>
          {t("ports.read")}
        </button>
        {onCancel && <button type="button" className={quiet} onClick={onCancel}>{t("common.cancel_btn")}</button>}
        {run?.running && <span className="text-slate-500">{t("ports.busy")}</span>}
      </div>
    </div>
  );
}

const DOT = (port: PortRow) => (port.up ? "bg-emerald-400" : port.enabled === false ? "bg-slate-700" : port.up === false ? "bg-slate-500" : "bg-slate-800");

function Ports({ read, node, tree, onOpen, onWhere, onAgain }: { read: DeviceRead; node: TreeNode; tree: Tree; onOpen: (node: TreeNode) => void; onWhere: (query: string) => void; onAgain: () => void }) {
  const net = useNet();
  const [filter, setFilter] = useState<PortFilter>("all");
  const [query, setQuery] = useState("");
  const [logical, setLogical] = useState(false);
  const [open, setOpen] = useState<string | null>(null);
  const [answers, setAnswers] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const rows = useMemo(() => portRows(read), [read]);
  const wanted = fold(query.trim());
  const usable = rows.filter((r) => logical || !r.logical);
  const shown = usable.filter((r) => portFits(r, filter) && (!wanted || fold([r.name, r.description, r.vlan, ...r.neighbours.map((n) => n.device)].join("\n")).includes(wanted)));
  const count = (f: PortFilter) => usable.filter((r) => portFits(r, f)).length;
  const problem = readProblem(read.report);
  const { refused, cut, unread } = gaps(read);
  const noErrors = !read.report.tables?.answers.some((a) => a.part === "errors" && a.state === "read") && !["huawei"].includes(read.kind);

  async function saveCsv() {
    const path = await save({ defaultPath: `${node.name.replace(/[<>:"/\\|?*]+/g, "_")}-ports.csv`, filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (!path) return;
    const head = ["port", "state", "vlan", "speed", "description", "bundle", "neighbour", "neighbour_port", "macs", "errors"].map((name) => t(`ports.csv_${name}`));
    const lines = shown.map((r) => [r.name, r.status, r.vlan, r.speed, r.description, r.group ?? "", r.neighbours.map((n) => n.device).join(" "), r.neighbours.map((n) => n.remotePort).join(" "), String(r.macs ?? ""), r.errors.map(([name, n]) => `${name} ${n}`).join(" ")]);
    api.bulkRunSave(path, toCsv([head, ...lines])).then(() => setError(null)).catch((err) => setError(errorText(err)));
  }

  const neighbourText = (n: NetNeighbour) => {
    const target = nodeOf(n, tree.nodes, [...net.ports.values(), ...net.where.values()]);
    const label = n.device || macText(n.chassis);
    const title = [n.device, n.address, n.remotePort, t(`ports.role_${n.role}`)].filter(Boolean).join(" · ");
    return target && target.id !== node.id ? (
      <button key={label + n.remotePort} type="button" className="max-w-full truncate text-sky-300 hover:underline" title={`${title}\n${t("ports.go_to", { name: target.name })}`} onClick={(e) => { e.stopPropagation(); onOpen(target); }}>
        {label} →
      </button>
    ) : (
      <span key={label + n.remotePort} className="max-w-full truncate text-slate-400" title={title}>{label}</span>
    );
  };

  return (
    <>
      <div className="flex shrink-0 flex-wrap items-center gap-1.5">
        {PORT_FILTERS.map((f) => (
          <button key={f} type="button" aria-pressed={filter === f} title={t(`ports.filter_${f}_hint`)} className={`${chip} ${filter === f ? chipOn : "border-slate-700"} ${count(f) === 0 ? "opacity-50" : ""}`} onClick={() => setFilter(f)}>
            {t(`ports.filter_${f}`)} {f === "errors" && noErrors ? "?" : count(f)}
          </button>
        ))}
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <input className={`${input} py-1 text-xs`} type="search" placeholder={t("ports.search")} aria-label={t("ports.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
        <label className="flex shrink-0 items-center gap-1 text-xs text-slate-400" title={t("ports.logical_hint")}>
          <input type="checkbox" checked={logical} onChange={(e) => setLogical(e.target.checked)} />
          {t("ports.logical")}
        </label>
      </div>
      <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-slate-800">
        <table className="w-full text-left text-xs" data-port-table>
          <thead className="sticky top-0 bg-slate-900 text-slate-500">
            <tr>
              <th className="px-2 py-1 font-medium">{t("ports.port")}</th>
              <th className="px-1 py-1 font-medium">VLAN</th>
              <th className="w-full px-1 py-1 font-medium">{t("ports.what")}</th>
              <th className="px-1 py-1 text-right font-medium" title={t("ports.macs_hint")}>MAC</th>
              <th className="px-2 py-1 text-right font-medium">{t("ports.errors")}</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((r) => {
              const bad = worstError(r);
              const macs = read.report.tables?.macs.filter((m) => m.port === r.name) ?? [];
              return [
                <tr key={r.name} className="cursor-pointer border-t border-slate-800/60 hover:bg-slate-800/60" aria-expanded={open === r.name} onClick={() => setOpen(open === r.name ? null : r.name)}>
                  <td className="whitespace-nowrap px-2 py-1" title={[r.status, r.speed, r.note].filter(Boolean).join(" · ")}>
                    <span className={`mr-1.5 inline-block h-2 w-2 rounded-full ${DOT(r)}`} />
                    <span className="font-mono text-slate-200">{r.name}</span>
                    {r.group && <span className="ml-1 text-[10px] text-slate-500">{r.group}</span>}
                  </td>
                  <td className="max-w-20 truncate px-1 py-1 tabular-nums text-slate-400">{r.vlan}</td>
                  <td className="max-w-0 px-1 py-1">
                    {r.description && <span className="block truncate text-slate-300" title={r.description}>{r.description}</span>}
                    {r.neighbours.length > 0 && <span className="flex flex-col items-start">{r.neighbours.map(neighbourText)}</span>}
                  </td>
                  <td className="px-1 py-1 text-right tabular-nums text-slate-400">{r.macs || ""}</td>
                  <td className={`px-2 py-1 text-right tabular-nums ${bad > 0 ? "text-red-400" : "text-slate-500"}`}>{bad || ""}</td>
                </tr>,
                open === r.name && (
                  <tr key={`${r.name} more`} data-port-more>
                    <td colSpan={5} className="select-text border-t border-slate-800/60 bg-slate-950/60 px-3 py-2 text-slate-400">
                      <p>{[r.status, r.speed, r.note, r.group && t("ports.member_of", { name: r.group })].filter(Boolean).join(" · ")}</p>
                      {r.neighbours.map((n) => (
                        <p key={n.device + n.remotePort}>{t("ports.neighbour")}: {[n.device, n.remotePort, n.address, macText(n.chassis), t(`ports.role_${n.role}`)].filter(Boolean).join(" · ")}</p>
                      ))}
                      {r.errors.length > 0 && <p className="text-amber-300">{r.errors.map(([name, n]) => `${name} ${n.toLocaleString(getLang())}`).join(" · ")}</p>}
                      {macs.slice(0, 50).map((m) => (
                        <button key={m.mac + m.vlan} type="button" className="mr-3 font-mono text-sky-300 hover:underline" title={t("where.title")} onClick={() => onWhere(macText(m.mac))}>
                          {macText(m.mac)}{m.vlan && <span className="text-slate-500"> VLAN {m.vlan}</span>}
                        </button>
                      ))}
                      {macs.length > 50 && <span>{t("ports.more_macs", { n: macs.length - 50 })}</span>}
                    </td>
                  </tr>
                ),
              ];
            })}
          </tbody>
        </table>
        {shown.length === 0 && <p className="p-3 text-xs text-slate-500">{t(rows.length === 0 ? "ports.none" : "run.no_match")}</p>}
      </div>
      {(error || problem) && <p className="shrink-0 select-text text-xs text-red-400">{error ?? problem}</p>}
      {answers && <div className="max-h-[45%] shrink-0 overflow-y-auto"><NetAnswers read={read} /></div>}
      <div className="flex shrink-0 flex-wrap items-center gap-2 text-xs text-slate-500">
        <span className="mr-auto">{t("ports.read_at", { when: new Date(read.at).toLocaleTimeString(getLang(), { timeStyle: "short" }) })}</span>
        <button type="button" aria-pressed={answers} className={`rounded px-2 py-1 hover:bg-slate-800 ${refused + cut + unread > 0 ? "text-amber-400" : ""}`} onClick={() => setAnswers(!answers)}>
          {unread > 0 ? t("ports.unread", { n: unread }) : refused + cut > 0 ? t("ports.refused_some", { n: refused + cut }) : t("ports.answers")}
        </button>
        <button type="button" className="rounded px-2 py-1 hover:bg-slate-800" onClick={() => void saveCsv()}>CSV</button>
        <button type="button" className="flex items-center gap-1 rounded border border-slate-700 px-2 py-1 text-slate-300 hover:bg-slate-800" onClick={onAgain}>
          <ChromeIcon name="refresh" size={12} />
          {t("ports.again")}
        </button>
      </div>
    </>
  );
}
