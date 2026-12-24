import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type ConfigDiff, type ConfigVersion, type Tree } from "../api";
import { baseOf, configFileName, histories, kindTitle, type DeviceHistory } from "../configBackup";
import { clearConfigRun, useConfigRun } from "../configListStore";
import { t, useLang } from "../i18n";
import { Frame, primary } from "./BulkCommand";
import ConfigAudit from "./ConfigAudit";
import ConfigChanges from "./ConfigChanges";
import ConfigList, { listState } from "./ConfigList";
import ConfigSearch, { type SearchState } from "./ConfigSearch";
import CopyButton from "./CopyButton";
import { box, Counts, small, when } from "./deviceParts";
import { input } from "./nodeFields";

type Tab = "list" | "changes" | "stored" | "search" | "audit";
const TABS: Tab[] = ["list", "changes", "stored", "search", "audit"];

/** What the window starts with. */
export interface ConfigBackupStart {
  /** Rows of the tree to back up, folders stand for the hosts in them; none = the list as it is. */
  ids: string[];
  /** Show what is stored of this one host, if there is something. */
  stored?: boolean;
  tab?: Tab;
  /** Show the devices of the list that could not be read. */
  failed?: boolean;
}

interface Props {
  start: ConfigBackupStart;
  tree: Tree;
  onClose: () => void;
}

interface View {
  name: Tab;
  /** Stored: the device, version and line to show. */
  node?: string;
  version?: string;
  line?: number;
}

const DAY = 24 * 3600;
/** Colours and signs of the lines of a difference. */
const MARK = {
  same: { sign: " ", row: "text-slate-400" },
  added: { sign: "+", row: "bg-emerald-900/40 text-emerald-300" },
  removed: { sign: "−", row: "bg-red-900/40 text-red-300" },
};

function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(0)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** Back up device configurations, see what is stored and what changed. */
export default function ConfigBackup({ start, tree, onClose }: Props) {
  useLang();
  const run = useConfigRun();
  const [versions, setVersions] = useState<ConfigVersion[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View | null>(start.stored ? null : { name: start.tab ?? "list" });
  // Both are kept while something else is looked at.
  const [list, setList] = useState(() => listState(start.ids, start.failed));
  const [search, setSearch] = useState<SearchState>({ text: "", asked: "", found: null });
  const load = useCallback(
    () =>
      api
        .configBackupList()
        .then(setVersions)
        .catch((err) => {
          setError(errorText(err));
          setVersions([]);
        }),
    [],
  );
  const running = !!run?.running;
  // Changes are listed as they come, everything when the run ends.
  const changed = running ? run.rows.filter((r) => r.report?.state === "changed").length : 0;
  useEffect(() => void load(), [load, running, changed]);
  const nodes = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const devices = useMemo(() => histories(versions ?? [], nodes), [versions, nodes]);

  if (!versions)
    return (
      <Frame title={t("config.title")} onClose={onClose} footer={<button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>}>
        <p className="flex-1 text-slate-500">{t("config.loading")}</p>
      </Frame>
    );
  // One host shows its history if there is one, else the list with it.
  const first: View = devices.some((d) => d.nodeId === start.ids[0]) ? { name: "stored", node: start.ids[0] } : { name: "list" };
  const now = view ?? first;
  // Nothing to look into: that page says so.
  const shown: View = devices.length === 0 && (now.name === "search" || now.name === "audit") ? { name: "stored" } : now;
  const tabs = (
    <div className="flex shrink-0 gap-1 border-b border-slate-800 text-xs" role="tablist">
      {TABS.map((name) => (
        <button key={name} type="button" role="tab" aria-selected={shown.name === name} className={`-mb-px border-b-2 px-3 py-1.5 ${shown.name === name ? "border-sky-500 text-slate-100" : "border-transparent text-slate-400 hover:text-slate-200"}`} onClick={() => setView({ name })}>
          {t(`config.tab_${name}`)}
        </button>
      ))}
    </div>
  );
  const onLine = (node: string, version: string, line?: number) => setView({ name: "stored", node, version, line });
  if (shown.name === "list") return <ConfigList tabs={tabs} tree={tree} devices={devices} state={list} onState={(change) => setList((prev) => ({ ...prev, ...change }))} onShow={onLine} onClose={onClose} />;
  if (shown.name === "changes") return <ConfigChanges tabs={tabs} tree={tree} devices={devices} onShow={onLine} onFailed={() => { setList((prev) => ({ ...prev, filter: "failed" })); setView({ name: "list" }); }} onClose={onClose} />;
  if (shown.name === "search") return <ConfigSearch tabs={tabs} devices={devices} state={search} onState={setSearch} onLine={onLine} onClose={onClose} />;
  if (shown.name === "audit") return <ConfigAudit tabs={tabs} devices={devices} onLine={onLine} onClose={onClose} />;
  return (
    <Stored
      key={`${shown.node} ${shown.version} ${shown.line}`}
      tabs={tabs}
      devices={devices}
      error={error}
      start={shown}
      onClose={onClose}
      onChanged={load}
      onBackUp={(id) => { setList(listState([id])); setView({ name: "list" }); }}
    />
  );
}

const AGES = [0, 1, 7, 30];

/** Everything that is stored: devices on the left, the versions of one on the right. */
function Stored({ tabs, devices, error, start, onClose, onChanged, onBackUp }: {
  tabs: ReactNode;
  devices: DeviceHistory[];
  error: string | null;
  start: { node?: string; version?: string; line?: number };
  onClose: () => void;
  onChanged: () => Promise<void>;
  onBackUp: (id: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [days, setDays] = useState(0);
  const [node, setNode] = useState(start.node);
  const [version, setVersion] = useState(start.version);
  const shown = useMemo(() => {
    const wanted = query.trim().toLocaleLowerCase();
    const since = days > 0 ? Date.now() / 1000 - days * DAY : null;
    return devices.filter((d) => (since === null || (d.changedAt ?? 0) >= since) && (!wanted || `${d.name}\n${d.host}\n${kindTitle(d.kind)}`.toLocaleLowerCase().includes(wanted)));
  }, [devices, query, days]);
  const device = devices.find((d) => d.nodeId === node) ?? shown[0];
  const total = devices.reduce((sum, d) => sum + d.versions.reduce((s, v) => s + v.stored, 0), 0);
  const selected = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    selected.current?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <Frame
      title={t("config.title")}
      onClose={onClose}
      footer={
        <>
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? t("config.space", { n: devices.length, size: size(total) })}</p>
          <button type="button" className={primary} onClick={onClose}>{t("common.close")}</button>
        </>
      }
    >
      {tabs}
      <div className="flex min-h-0 flex-1 gap-3">
        <div className="flex w-72 shrink-0 flex-col gap-2">
          <input className={`${input} py-1 text-xs`} type="search" placeholder={t("config.search")} aria-label={t("config.search")} value={query} onChange={(e) => setQuery(e.target.value)} />
          <select className={`${input} py-1 text-xs`} aria-label={t("config.age")} value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {AGES.map((n) => (
              <option key={n} value={n}>
                {n === 0 ? t("config.age_all") : n === 1 ? t("config.age_day") : t("config.age_days", { n })}
              </option>
            ))}
          </select>
          <ul className="min-h-0 flex-1 overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-devices>
            {shown.map((d) => (
              <li key={d.nodeId} className="border-b border-slate-800/60 [content-visibility:auto]">
                <button
                  type="button"
                  ref={d === device ? selected : undefined}
                  aria-pressed={d === device}
                  className={`w-full px-3 py-1.5 text-left ${d === device ? "bg-sky-900/40" : "hover:bg-slate-800/60"}`}
                  onClick={() => {
                    setNode(d.nodeId);
                    setVersion(undefined);
                  }}
                >
                  <span className="flex items-center gap-2">
                    <span className="truncate font-medium text-slate-200">{d.name}</span>
                    <span className="ml-auto shrink-0 text-[10px] text-slate-500">{kindTitle(d.kind)}</span>
                  </span>
                  <span className="block truncate text-slate-500">
                    {d.changedAt ? t("config.changed_at", { when: when(d.changedAt) }) : t("config.no_change")}
                    {!d.inTree && <span className="text-amber-400"> · {t("config.gone")}</span>}
                  </span>
                </button>
              </li>
            ))}
            {shown.length === 0 && <li className="p-3 leading-relaxed text-slate-500">{t(devices.length === 0 ? "config.empty" : "run.no_match")}</li>}
          </ul>
        </div>
        {device && <Device key={device.nodeId} device={device} version={device.nodeId === node ? version : undefined} line={device.nodeId === start.node ? start.line : undefined} onBackUp={() => onBackUp(device.nodeId)} onChanged={onChanged} />}
      </div>
    </Frame>
  );
}

function Device({ device, version, line, onBackUp, onChanged }: { device: DeviceHistory; version?: string; /** Line of that version to show. */ line?: number; onBackUp: () => void; onChanged: () => Promise<void> }) {
  const { versions } = device;
  const [id, setId] = useState(version);
  const [base, setBase] = useState<string | null>(null);
  const [whole, setWhole] = useState(line !== undefined);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const current = versions.find((v) => v.id === id) ?? versions[0]!;
  const before = versions.find((v) => v.id === base && v.id !== current.id) ?? baseOf(versions, current.id);
  const previous = baseOf(versions, current.id);
  const diffing = !whole && !!before;

  async function saveText() {
    setNote(null);
    try {
      // A configuration holds password hashes; the vault keeps them encrypted, a file does not.
      const ok = await ask(t("config.save_warning"), { title: "RustRemote", kind: "warning", okLabel: t("config.save_ok"), cancelLabel: t("common.cancel") });
      if (!ok) return;
      const path = await save({ defaultPath: configFileName(device.name, current.takenAt), filters: [{ name: "TXT", extensions: ["txt", "cfg", "conf"] }] });
      if (!path) return;
      await api.bulkRunSave(path, await api.configBackupText(current.id));
      setNote({ ok: true, text: t("run.saved", { path }) });
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  async function remove(ids: string[], question: string) {
    if (!(await confirmDelete(question))) return;
    setNote(null);
    try {
      await api.configBackupDelete(ids);
      clearConfigRun();
      setId(undefined);
      await onChanged();
    } catch (err) {
      setNote({ ok: false, text: errorText(err) });
    }
  }

  const label = (v: ConfigVersion) => `${when(v.takenAt)}${v.complete ? "" : ` (${t("config.half")})`}`;
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-2 text-xs" data-config-device>
      <div className="flex items-center gap-2">
        <span className="truncate text-sm font-semibold">{device.name}</span>
        <span className="truncate font-mono text-slate-500">{device.host}</span>
        <span className="ml-auto shrink-0 text-slate-500">{t("config.checked_at", { when: when(device.checkedAt) })}</span>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <select className={`${input} text-xs`} style={{ width: "auto", paddingBlock: "0.25rem" }} aria-label={t("config.version")} value={current.id} onChange={(e) => setId(e.target.value)}>
          {versions.map((v) => (
            <option key={v.id} value={v.id}>
              {label(v)}
            </option>
          ))}
        </select>
        {before && (
          <span className="flex overflow-hidden rounded-md border border-slate-700">
            {[false, true].map((all) => (
              <button key={String(all)} type="button" aria-pressed={whole === all} className={`px-2 py-1 ${whole === all ? "bg-sky-900/60 text-sky-200" : "hover:bg-slate-800"}`} onClick={() => setWhole(all)}>
                {t(all ? "config.whole" : "config.diff")}
              </button>
            ))}
          </span>
        )}
        {diffing && versions.length > 2 && (
          <label className="flex items-center gap-1.5 text-slate-400">
            {t("config.against")}
            <select className={`${input} text-xs`} style={{ width: "auto", paddingBlock: "0.25rem" }} value={before.id} onChange={(e) => setBase(e.target.value)}>
              {versions
                .filter((v) => v.id !== current.id)
                .map((v) => (
                  <option key={v.id} value={v.id}>
                    {label(v)}
                  </option>
                ))}
            </select>
          </label>
        )}
        <span className="ml-auto flex gap-1.5">
          <button type="button" className={small} disabled={!device.inTree} onClick={onBackUp}>{t("config.back_up")}</button>
          <button type="button" className={small} onClick={() => void saveText()}>{t("config.save")}</button>
          <button type="button" className={`${small} text-red-400`} onClick={() => void remove(versions.map((v) => v.id), t("config.delete_all_confirm", { n: versions.length, name: device.name }))}>{t("common.delete")}</button>
        </span>
      </div>
      {previous && current.added !== null && !base && (
        <p className="text-slate-400">{t("config.between", { from: when(previous.checkedAt), to: when(current.takenAt) })}</p>
      )}
      {current.note && <p className="select-text text-slate-400">{t("config.note")} <span className="font-mono text-slate-300">{current.note}</span></p>}
      {!current.complete && <p className="text-amber-400">{t("config.no_end")}</p>}
      {current.kind === "fortigate" && diffing && <p className="text-slate-500">{t("config.fortigate_secrets")}</p>}
      {note && <p role="status" className={`select-text ${note.ok ? "text-slate-400" : "text-red-400"}`}>{note.text}</p>}
      {diffing ? <Difference key={`${before.id} ${current.id}`} old={before.id} now={current.id} /> : <WholeText key={current.id} version={current} line={current.id === version ? line : undefined} />}
    </div>
  );
}

function Difference({ old, now }: { old: string; now: string }) {
  const [diff, setDiff] = useState<ConfigDiff | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    api
      .configBackupDiff(old, now)
      .then((d) => !gone && setDiff(d))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [old, now]);
  const text = useMemo(
    () => diff?.parts.map((p) => [`@@ ${p.section.join(" > ")}`, ...p.lines.map((l) => `${{ same: " ", added: "+", removed: "-" }[l.change]}${l.text}`)].join("\n")).join("\n") ?? "",
    [diff],
  );
  if (error) return <p className="flex-1 select-text text-red-400">{error}</p>;
  if (!diff) return <p className="flex-1 text-slate-500">{t("config.loading")}</p>;
  return (
    <>
      <div className="flex shrink-0 items-center gap-2 text-slate-400">
        <Counts added={diff.added} removed={diff.removed} />
        {text && <CopyButton text={text} />}
        {diff.cut && <span className="text-amber-400">{t("config.diff_cut")}</span>}
      </div>
      <div className={box} data-config-diff>
        {diff.parts.length === 0 && <p className="p-3 font-sans text-slate-500">{t("config.diff_none")}</p>}
        {diff.parts.map((part, n) => (
          <div key={n} className="w-max min-w-full border-b border-slate-800 [content-visibility:auto]">
            {(part.section.length > 0 || n > 0) && <p className="bg-slate-900 px-3 py-0.5 text-sky-400">{part.section.join(" › ") || "⋯"}</p>}
            {part.lines.map((line, i) => (
              <div key={i} className={`flex ${MARK[line.change].row}`}>
                <span aria-hidden="true" className="w-12 shrink-0 select-none pr-2 text-right text-slate-600">{line.new ?? line.old}</span>
                <span className="w-4 shrink-0 select-none">{MARK[line.change].sign}</span>
                <span className="whitespace-pre pr-3">{line.text}</span>
              </div>
            ))}
          </div>
        ))}
      </div>
    </>
  );
}

function WholeText({ version, line }: { version: ConfigVersion; line?: number }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    api
      .configBackupText(version.id)
      .then((all) => !gone && setText(all))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [version.id]);
  const marked = useRef<HTMLElement>(null);
  useEffect(() => {
    marked.current?.scrollIntoView({ block: "center" });
  }, [text]);
  // The line that was found, between what is above and below it.
  const parts = useMemo(() => {
    if (!text || !line) return null;
    const lines = text.split("\n");
    return { above: lines.slice(0, line - 1).join("\n"), line: lines[line - 1] ?? "", below: lines.slice(line).join("\n") };
  }, [text, line]);
  if (error) return <p className="flex-1 select-text text-red-400">{error}</p>;
  return (
    <>
      <div className="flex shrink-0 items-center gap-2 text-slate-400">
        {t("config.lines", { n: version.lines, size: size(version.bytes), stored: size(version.stored) })}
        {text && <CopyButton text={text} />}
      </div>
      <pre className={`${box} p-3 text-slate-200`} data-config-text>
        {parts ? (
          <>
            {parts.above}
            {parts.above && "\n"}
            <mark ref={marked} className="block bg-sky-900 text-sky-200">{parts.line || " "}</mark>
            {parts.below}
          </>
        ) : (
          text ?? t("config.loading")
        )}
      </pre>
    </>
  );
}
