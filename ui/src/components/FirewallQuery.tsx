import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText, type FirewallKind, type PlannedHost, type PolicyQuery, type QueryResult, type Transport, type Tree, type TreeNode } from "../api";
import { kindTitle } from "../configBackup";
import { FIREWALL_KINDS, firewallsOf, outcomeOfQuery, queryReport, type Outcome } from "../firewall";
import { getLang, t, useLang } from "../i18n";
import { firstScope, pathOf, scopeHosts, scopesOf } from "../siteScope";
import { Frame, plain, primary, PROBLEMS, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import { input } from "./nodeFields";

/** What the window starts with. */
export interface FirewallQueryStart {
  /** The firewall; null = still to be chosen. */
  id: string | null;
  /** Where the traffic goes, from a port test. */
  destination?: string;
  port?: number;
  /** Host the question is about: the firewalls of its place come first. */
  near?: string | null;
}

const EMPTY: PolicyQuery = { source: "", sourcePort: 50000, destination: "", destinationPort: 443, protocol: "tcp", from: "", to: "", vdom: "" };
/** What was typed last, per firewall: the next question is often about the same zones. */
const lastQuery = new Map<string, PolicyQuery>();
const lastKind = new Map<string, FirewallKind>();

/** Choose the firewall and see where the command would go, as whom. */
export function useFirewall(tree: Tree, start: string | null, only?: FirewallKind, near: string | null = null) {
  const choice = useMemo(() => {
    const all = firewallsOf(tree);
    if (!only) return all;
    const other = all.known.filter((k) => k.kind !== only).map((k) => k.node);
    return { known: all.known.filter((k) => k.kind === only), others: [...other, ...all.others] };
  }, [tree, only]);
  /** Firewalls in the nearest folder around the host that has any. */
  const close = useMemo(() => {
    const ids = choice.known.map((k) => k.node.id);
    const scope = near ? firstScope(scopesOf(tree, ids, near), near, null) : undefined;
    const inside = new Set(scopeHosts(tree, scope).map((h) => h.id));
    return choice.known.filter((k) => inside.has(k.node.id));
  }, [tree, choice, near]);
  const far = choice.known.filter((k) => !close.includes(k));
  const [id, setId] = useState(() => {
    if (start) return start;
    const likely = near ? close : choice.known;
    return likely.length === 1 ? likely[0]!.node.id : "";
  });
  const option = (n: TreeNode) => (
    <option key={n.id} value={n.id}>{`${n.name} (${n.host})${n.parent ? ` · ${pathOf(tree, n.parent)}` : ""}`}</option>
  );
  const [plan, setPlan] = useState<PlannedHost | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setPlan(null);
    setError(null);
    if (!id) return;
    let gone = false;
    api
      .bulkRunPlan([id])
      .then(([first]) => !gone && setPlan(first ?? null))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
  }, [id]);
  const node = tree.nodes.find((n) => n.id === id);
  const problem = plan?.problem ? t(PROBLEMS.has(plan.problem) ? `run.problem_${plan.problem}` : "run.problem_other") : error;
  const field = (
    <Field label={t("fw.device")} wide>
      <select className={input} value={id} onChange={(e) => setId(e.target.value)} aria-label={t("fw.device")}>
        <option value="">{t("fw.choose")}</option>
        {close.length > 0 && <optgroup label={t("fw.close")}>{close.map((k) => option(k.node))}</optgroup>}
        {far.length > 0 && <optgroup label={t("fw.known")}>{far.map((k) => option(k.node))}</optgroup>}
        <optgroup label={t("fw.others")}>
          {/* The one it was opened for is always in the list. */}
          {[...tree.nodes.filter((n) => n.id === start && ![...choice.known.map((k) => k.node), ...choice.others].includes(n)), ...choice.others].map(option)}
        </optgroup>
      </select>
      {problem && <span className="text-xs text-amber-400">{problem}</span>}
    </Field>
  );
  const target = plan && !plan.problem ? { id: plan.id, host: plan.host, port: plan.port, username: plan.username } : null;
  return { id, name: node?.name ?? "", port: plan?.port || node?.port || 22, target, field, guessed: choice.known.find((k) => k.node.id === id)?.kind };
}

export function Field({ label, hint, wide, children }: { label: string; hint?: string; wide?: boolean; children: React.ReactNode }) {
  return (
    <label className={`flex min-w-0 flex-col gap-1 ${wide ? "col-span-2" : ""}`}>
      <span className="text-xs text-slate-400">{label}</span>
      {children}
      {hint && <span className="text-xs text-slate-500">{hint}</span>}
    </label>
  );
}

/** The command exactly as it will be typed, or why it cannot be. */
export function CommandLine({ command, target, problem }: { command: string | null; target: { host: string; username: string } | null; problem: string | null }) {
  return (
    <div className="shrink-0 rounded-md border border-slate-800 bg-slate-950 px-3 py-2 text-xs" data-firewall-command>
      <p className="mb-1 text-slate-500">{target ? t("fw.will_send", { user: target.username, host: target.host }) : t("fw.will_send_none")}</p>
      {command ? <code className="select-text break-all text-slate-200">{command}</code> : <span className="text-slate-500">{problem ?? "…"}</span>}
    </div>
  );
}

/** The command made by Rust for what is typed; the last answer wins. */
export function useCommand(make: () => Promise<string>, key: string): { command: string | null; problem: string | null } {
  const [made, setMade] = useState<{ key: string; command: string | null; problem: string | null }>({ key: "", command: null, problem: null });
  useEffect(() => {
    let gone = false;
    make()
      .then((command) => !gone && setMade({ key, command, problem: null }))
      .catch((err) => !gone && setMade({ key, command: null, problem: errorText(err) }));
    return () => {
      gone = true;
    };
    // The key stands for what is typed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  // An older command must not be sent for newer fields.
  return made.key === key ? made : { command: null, problem: made.problem };
}

const COLOR: Record<Outcome, string> = {
  allow: "border-emerald-700 bg-emerald-900/40 text-emerald-300",
  deny: "border-red-800 bg-red-900/40 text-red-300",
  no_rule: "border-red-800 bg-red-900/40 text-red-300",
  matched: "border-sky-800 bg-sky-900/40 text-sky-200",
  unclear: "border-amber-800 bg-amber-900/40 text-amber-200",
  unfinished: "border-amber-800 bg-amber-900/40 text-amber-200",
};

function sentence(outcome: Outcome, result: QueryResult, kind: FirewallKind): string {
  const number = result.answer?.rule ?? "";
  const name = result.stored?.name;
  const rule = name ? `${number} "${name}"` : kind === "fortigate" ? number : `"${number}"`;
  switch (outcome) {
    case "allow":
    case "deny":
    case "matched":
      return t(`fw.result_${outcome}`, { rule });
    case "no_rule":
      return t(kind === "paloalto" ? "fw.no_rule_paloalto" : "fw.no_rule_fortigate");
    case "unclear":
      return t("fw.result_unclear");
    case "unfinished":
      if (result.question) return t("run.question", { text: result.question });
      return result.state === "no_prompt" ? t("run.no_prompt") : t("fw.result_unfinished", { state: t(`run.state_${result.state}`) });
  }
}

function Answer({ result, kind, host, command }: { result: QueryResult; kind: FirewallKind; host: string; command: string }) {
  const outcome = outcomeOfQuery(result);
  const text = sentence(outcome, result, kind);
  const { stored } = result;
  const look = `show firewall policy ${result.answer?.rule ?? ""}`;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3" data-firewall-answer={outcome}>
      <div className={`flex shrink-0 items-start gap-2 rounded-md border px-3 py-2 ${COLOR[outcome]}`}>
        <p className="min-w-0 flex-1 select-text">{text}</p>
        <CopyButton text={queryReport(host, command, text, result)} />
      </div>
      {result.answer?.verdict === "matched" && (
        <p className="shrink-0 select-text text-xs text-slate-400">
          {stored
            ? t(stored.disabled ? "fw.stored_disabled" : "fw.stored_from", { date: new Date(stored.checkedAt * 1000).toLocaleString(getLang(), { dateStyle: "medium", timeStyle: "short" }) })
            : t("fw.no_stored")}{" "}
          {!stored && <code className="rounded bg-slate-800 px-1 text-slate-300">{look}</code>}
          {!stored && <span className="inline-block align-middle"><CopyButton text={look} /></span>}
        </p>
      )}
      <div className="min-h-0 flex-1 overflow-auto rounded-md border border-slate-800 bg-slate-950 p-3 text-xs">
        {stored && <pre className="mb-3 select-text whitespace-pre-wrap border-b border-slate-800 pb-3 text-slate-300">{stored.lines.join("\n")}</pre>}
        <p className="mb-1 text-slate-500">{t("fw.raw")}</p>
        <pre className="select-text whitespace-pre-wrap break-all text-slate-300">{result.text.trim() || t("fw.raw_empty")}</pre>
      </div>
    </div>
  );
}

/** Ask a firewall which of its rules some traffic would hit. */
export default function FirewallQuery({ start, tree, onClose }: { start: FirewallQueryStart; tree: Tree; onClose: () => void }) {
  useLang();
  const firewall = useFirewall(tree, start.id, undefined, start.near);
  const { id, target, guessed } = firewall;
  const [chosenKind, setChosenKind] = useState<FirewallKind | null>(null);
  const kind = chosenKind ?? lastKind.get(id) ?? guessed ?? null;
  const [query, setQuery] = useState<PolicyQuery>(() => ({
    ...(lastQuery.get(start.id ?? "") ?? EMPTY),
    ...(start.destination !== undefined && { destination: start.destination }),
    ...(start.port && { destinationPort: start.port, protocol: "tcp" as const }),
  }));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<{ result: QueryResult; kind: FirewallKind; host: string; command: string } | null>(null);
  const open = useRef(true);
  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
      void api.firewallStop().catch(() => undefined);
    };
  }, []);
  // Another firewall has other zones and maybe another maker.
  const shownFor = useRef(id);
  useEffect(() => {
    if (shownFor.current === id) return;
    shownFor.current = id;
    setChosenKind(null);
    setDone(null);
    const last = lastQuery.get(id);
    setQuery((q) => ({ ...q, from: last?.from ?? "", to: last?.to ?? "", vdom: last?.vdom ?? "" }));
  }, [id]);

  // Ping only where the maker says how to ask about it.
  const asked: PolicyQuery = query.protocol === "icmp" && kind !== "paloalto" ? { ...query, protocol: "tcp" } : query;
  const { command, problem } = useCommand(() => (kind ? api.firewallQueryCommand(kind, asked) : Promise.reject(t("fw.choose_kind"))), JSON.stringify([kind, asked]));
  const set = (patch: Partial<PolicyQuery>) => {
    setQuery({ ...asked, ...patch });
    // The answer was for what stood there before.
    setDone(null);
  };
  const port = (text: string) => Math.min(65535, Number(text.replace(/\D/g, "")) || 0);

  async function go() {
    if (!command || !target || !kind || busy) return;
    lastQuery.set(id, asked);
    lastKind.set(id, kind);
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const result = await api.firewallQueryRun(target, kind, asked, command);
      if (open.current) setDone({ result, kind, host: firewall.name, command });
    } catch (err) {
      if (open.current) setError(errorText(err));
    } finally {
      if (open.current) setBusy(false);
    }
  }

  const text = (key: "source" | "destination" | "from" | "to" | "vdom", placeholder: string) => (
    <input className={input} name={key} value={query[key]} placeholder={placeholder} spellCheck={false} autoComplete="off" onChange={(e) => set({ [key]: e.target.value })} />
  );
  const zones = kind !== "fortigate";
  return (
    <Frame
      title={t("fw.title")}
      onClose={onClose}
      footer={
        <>
          <p className="mr-auto text-xs text-slate-500">{t("fw.read_only")}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.close")}</button>
          {busy ? (
            <button type="button" className={plain} onClick={() => void api.firewallStop().catch(() => undefined)}>{t("run.stop")}</button>
          ) : (
            <button type="submit" form="firewall-query" className={primary} disabled={!command || !target}>{t("fw.ask")}</button>
          )}
        </>
      }
    >
      <form
        id="firewall-query"
        className="grid shrink-0 grid-cols-4 gap-x-3 gap-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
      >
        {firewall.field}
        <Field label={t("fw.kind")}>
          <select className={input} value={kind ?? ""} aria-label={t("fw.kind")} onChange={(e) => {
              setChosenKind(e.target.value as FirewallKind);
              setDone(null);
            }}>
            {!kind && <option value="">{t("fw.choose")}</option>}
            {FIREWALL_KINDS.map((k) => (
              <option key={k} value={k}>{k === "juniper" ? "Juniper SRX" : kindTitle(k)}</option>
            ))}
          </select>
        </Field>
        <Field label={t("fw.protocol")}>
          <select className={input} value={asked.protocol} aria-label={t("fw.protocol")} onChange={(e) => set({ protocol: e.target.value as Transport })}>
            <option value="tcp">TCP</option>
            <option value="udp">UDP</option>
            {kind === "paloalto" && <option value="icmp">ICMP (ping)</option>}
          </select>
        </Field>
        <Field label={t("fw.source")}>{text("source", "10.20.4.15")}</Field>
        <Field label={t("fw.destination")} hint={t("fw.destination_hint")}>{text("destination", "10.30.1.8")}</Field>
        <Field label={t("fw.destination_port")}>
          <input className={input} name="port" inputMode="numeric" disabled={asked.protocol === "icmp"} value={query.destinationPort || ""} onChange={(e) => set({ destinationPort: port(e.target.value) })} />
        </Field>
        {kind !== "paloalto" ? (
          <Field label={t("fw.source_port")} hint={t("fw.source_port_hint")}>
            <input className={input} name="sourcePort" inputMode="numeric" value={query.sourcePort || ""} onChange={(e) => set({ sourcePort: port(e.target.value) })} />
          </Field>
        ) : (
          <span />
        )}
        <Field label={t(zones ? "fw.from_zone" : "fw.interface")} hint={zones ? undefined : t("fw.interface_hint")}>{text("from", zones ? "trust" : "port2")}</Field>
        {zones ? (
          <Field label={t("fw.to_zone")}>{text("to", "untrust")}</Field>
        ) : (
          <Field label="VDOM" hint={t("fw.vdom_hint")}>{text("vdom", "")}</Field>
        )}
        {kind === "paloalto" && !(query.from.trim() && query.to.trim()) && <p className="col-span-2 self-end pb-2 text-xs text-amber-400">{t("fw.zones_missing")}</p>}
      </form>
      <CommandLine command={command} target={target} problem={problem} />
      {busy && <p role="status" className="text-slate-400">{t("fw.asking")}</p>}
      {error && <p role="alert" className="select-text whitespace-pre-line text-red-400">{error}</p>}
      {done ? <Answer {...done} /> : <div className="flex-1" />}
    </Frame>
  );
}
