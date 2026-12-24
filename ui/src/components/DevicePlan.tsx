import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api, errorText, type ConfigKind, type ConfirmedDevice, type PlannedHost, type Tree, type TreeNode } from "../api";
import { canRun, repeated } from "../bulkRun";
import { CONFIG_KINDS, guessKinds, kindTitle } from "../configBackup";
import { configKind, deviceKinds, learnKinds } from "../deviceKind";
import { t } from "../i18n";
import { hostsOf } from "../selection";
import { scopeHosts, scopesOf, type Scope } from "../siteScope";
import { Frame, plain, primary, PROBLEMS, quiet } from "./BulkCommand";
import { input } from "./nodeFields";
import ScopeSelect from "./ScopeSelect";

interface Props {
  title: string;
  /** Folders stand for the hosts in them; none = every device that is known. */
  ids: string[];
  tree: Tree;
  /** What each kind is sent. */
  commands: Record<ConfigKind, string[]>;
  /** Kinds that are certain and cannot be changed here. */
  fixed?: ReadonlyMap<string, ConfigKind>;
  /** What is done with the answers. */
  note: string;
  go: (n: number) => string;
  /** Something is still missing to start. */
  blocked?: boolean;
  side?: ReactNode;
  children?: ReactNode;
  onGo: (devices: ConfirmedDevice[], names: ReadonlyMap<string, string>) => void;
  onBack?: () => void;
  onClose: () => void;
}

/** The devices, their kind and what they will be sent, before anything is. */
export default function DevicePlan({ title, ids, tree, commands, fixed, note, go, blocked, side, children, onGo, onBack, onClose }: Props) {
  const whole = ids.length === 0;
  const [scope, setScope] = useState<Scope>(null);
  const scopes = useMemo(() => (whole ? scopesOf(tree, guessKinds(tree, tree.nodes.filter(canRun)).keys(), null) : null), [tree, whole]);
  const hosts = useMemo(() => (whole ? scopeHosts(tree, scope) : hostsOf(tree, ids)).filter(canRun), [tree, ids, whole, scope]);
  const [read, setRead] = useState<Record<string, ConfigKind> | null>(null);
  // What was set is right, then what worked the last time; the name is only a guess.
  const guessed = useMemo(() => {
    const kinds = guessKinds(tree, hosts);
    const all = deviceKinds(tree);
    for (const host of hosts) {
      const kind = fixed?.get(host.id) ?? (all.get(host.id)?.from === "set" ? null : read?.[host.id]);
      if (kind) kinds.set(host.id, kind);
    }
    return kinds;
  }, [tree, hosts, fixed, read]);
  const [chosenKinds, setChosenKinds] = useState<ReadonlyMap<string, ConfigKind>>(new Map());
  const [off, setOff] = useState<ReadonlySet<string>>(new Set());
  const [on, setOn] = useState<ReadonlySet<string>>(new Set());
  const [plans, setPlans] = useState<ReadonlyMap<string, PlannedHost>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const [unknownOpen, setUnknownOpen] = useState(false);
  const kindOf = (id: string) => chosenKinds.get(id) ?? guessed.get(id);
  useEffect(() => {
    api
      .deviceKinds()
      .then(setRead)
      .catch((err) => {
        setError(errorText(err));
        setRead({});
      });
  }, []);

  // Rows keep their place when a kind is chosen.
  const known = hosts.filter((h) => guessed.has(h.id));
  const unknown = hosts.filter((h) => !guessed.has(h.id));
  const openUnknown = unknownOpen || (known.length === 0 && unknown.length > 0 && ids.length > 0);

  // Address and user are looked up for hosts that can be chosen, not for all.
  const wanted = read ? hosts.filter((h) => kindOf(h.id) && !plans.has(h.id)).map((h) => h.id) : [];
  const wantedKey = wanted.join();
  useEffect(() => {
    if (wanted.length === 0) return;
    let gone = false;
    api
      .bulkRunPlan(wanted)
      .then((list) => !gone && setPlans((prev) => new Map([...prev, ...list.map((p) => [p.id, p] as const)])))
      .catch((err) => !gone && setError(errorText(err)));
    return () => {
      gone = true;
    };
    // The key stands for the list.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedKey]);

  const ready = hosts.filter((h) => kindOf(h.id) && plans.get(h.id) && !plans.get(h.id)!.problem);
  const again = repeated(ready.map((h) => plans.get(h.id)!));
  const isOn = (id: string) => on.has(id) || (!off.has(id) && !again.has(id));
  const chosen = ready.filter((h) => isOn(h.id));
  const toggle = (id: string) => {
    const next = !isOn(id);
    const change = (add: boolean) => (prev: ReadonlySet<string>) => {
      const set = new Set(prev);
      if (add) set.add(id);
      else set.delete(id);
      return set;
    };
    setOn(change(next));
    setOff(change(!next));
  };
  const setKind = (list: TreeNode[], kind: string) =>
    setChosenKinds((prev) => {
      const next = new Map(prev);
      for (const host of list) {
        if (kind) next.set(host.id, kind as ConfigKind);
        else next.delete(host.id);
      }
      return next;
    });
  const kinds = [...new Set(chosen.map((h) => kindOf(h.id)!))];

  const confirm = () => {
    const devices = chosen.map((h) => {
      const { id, host, port, username } = plans.get(h.id)!;
      return { id, host, port, username, kind: kindOf(id)! };
    });
    learnKinds(tree, devices, configKind);
    onGo(devices, new Map(hosts.map((h) => [h.id, h.name])));
  };

  const kindSelect = (value: string, label: string, onChange: (kind: string) => void, empty: string) => (
    <select className={`${input} shrink-0 text-xs`} style={{ width: "10rem", paddingBlock: "0.125rem" }} aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
      {(!value || empty) && <option value="">{empty || t("config.choose_kind")}</option>}
      {CONFIG_KINDS.map((kind) => (
        <option key={kind} value={kind}>
          {kindTitle(kind)}
        </option>
      ))}
    </select>
  );
  const row = (host: TreeNode) => {
    const kind = kindOf(host.id);
    const plan = plans.get(host.id);
    const usable = !!kind && !!plan && !plan.problem;
    return (
      <li key={host.id} className="flex items-center gap-2 px-3 py-1 hover:bg-slate-800/60 [content-visibility:auto]">
        <label className="flex min-w-0 flex-1 items-center gap-2">
          <input type="checkbox" disabled={!usable} checked={usable && isOn(host.id)} onChange={() => toggle(host.id)} />
          <span className="w-48 shrink-0 truncate" title={host.name}>{host.name}</span>
          <span className="w-52 shrink-0 truncate font-mono text-slate-400">
            {plan?.username && `${plan.username}@`}
            {plan?.host || host.host}
          </span>
          {plan?.problem && <span className="truncate text-amber-400">{t(PROBLEMS.has(plan.problem) ? `run.problem_${plan.problem}` : "run.problem_other")}</span>}
          {again.has(host.id) && <span className="truncate text-amber-400">{t("run.repeated")}</span>}
        </label>
        {kind && fixed?.has(host.id)
          ? <span className="shrink-0 text-slate-400">{kindTitle(kind)}</span>
          : kindSelect(kind ?? "", t("config.kind_of", { name: host.name }), (next) => setKind([host], next), guessed.has(host.id) ? "" : t("config.choose_kind"))}
      </li>
    );
  };

  return (
    <Frame
      title={title}
      onClose={onClose}
      side={side}
      footer={
        <>
          <p className={`mr-auto text-xs ${error ? "select-text text-red-400" : "text-slate-500"}`}>{error ?? note}</p>
          <button type="button" className={quiet} onClick={onClose}>{t("common.cancel_btn")}</button>
          {onBack && <button type="button" className={plain} onClick={onBack}>{t("common.back")}</button>}
          <button type="button" data-config-go className={primary} disabled={!!blocked || chosen.length === 0 || wanted.length > 0} onClick={(e) => e.detail <= 1 && confirm()}>
            {go(chosen.length)}
          </button>
        </>
      }
    >
      {children}
      {scopes && (scopes.others.length > 1 || scope) && <ScopeSelect scopes={scopes} value={scope} onChange={setScope} />}
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-plan>
        {!read && <p className="p-3 text-slate-500">{t("config.loading")}</p>}
        {read && known.length > 0 && <ul className="py-1">{known.map(row)}</ul>}
        {hosts.length === 0 && <p className="p-3 text-slate-500">{t("config.no_hosts")}</p>}
        {read && known.length === 0 && ids.length === 0 && hosts.length > 0 && <p className="p-3 text-slate-500">{t("config.none_known")}</p>}
        {read && unknown.length > 0 && (
          <>
            <div className="flex items-center gap-2 border-y border-slate-800 bg-slate-900 px-3 py-1.5 text-slate-400">
              <span className="mr-auto">{t("config.unknown", { n: unknown.length })}</span>
              {openUnknown ? (
                kindSelect("", t("config.kind_for_all"), (kind) => kind && setKind(unknown, kind), t("config.kind_for_all"))
              ) : (
                <button type="button" className="rounded border border-slate-700 px-2 py-0.5 hover:bg-slate-800" onClick={() => setUnknownOpen(true)}>{t("config.unknown_show")}</button>
              )}
            </div>
            {openUnknown && <ul className="py-1">{unknown.map(row)}</ul>}
          </>
        )}
      </div>
      {kinds.length > 0 && (
        <div className="max-h-28 shrink-0 space-y-1 overflow-y-auto text-xs leading-relaxed text-slate-500" data-config-commands>
          {t("config.sent")}
          {kinds.map((kind) => (
            <p key={kind}>
              {kindTitle(kind)}
              {commands[kind].map((command) => (
                <span key={command}>
                  {" "}
                  <code className="whitespace-nowrap rounded bg-slate-800 px-1 text-slate-300">{command}</code>
                </span>
              ))}
            </p>
          ))}
        </div>
      )}
    </Frame>
  );
}
