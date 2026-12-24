import { useEffect, useState, type ReactNode } from "react";
import { api, errorText, type ConfirmedDevice, type PlannedHost, type TreeNode } from "../api";
import { repeated } from "../bulkRun";
import { t } from "../i18n";
import { Frame, primary, PROBLEMS, quiet } from "./BulkCommand";
import { input } from "./nodeFields";

interface Props<Kind extends string> {
  title: string;
  /** Everything that can be chosen, in the order of the tree. */
  hosts: TreeNode[];
  /** The hosts are simply all there are, not a selection. */
  all: boolean;
  /** Kinds by host id. */
  guessed: ReadonlyMap<string, Kind>;
  kinds: { id: Kind; title: string }[];
  commandsOf: (kind: Kind) => string[];
  /** Hosts that start without a tick. */
  without?: ReadonlySet<string>;
  /** Beside the buttons. */
  note: string;
  go: (n: number) => string;
  side?: ReactNode;
  /** Above the list: which hosts are in it. */
  picker?: ReactNode;
  /** Said instead of the list. */
  empty?: string | null;
  onClose: () => void;
  onGo: (devices: ConfirmedDevice<Kind>[], names: ReadonlyMap<string, string>) => void;
}

/** The devices with their kind and what they will be sent, before anything is. */
export default function NetPlan<Kind extends string>({ title, hosts, all, guessed, kinds, commandsOf, without, note, go, side, picker, empty, onClose, onGo }: Props<Kind>) {
  const [chosenKinds, setChosenKinds] = useState<ReadonlyMap<string, Kind>>(new Map());
  const [off, setOff] = useState<ReadonlySet<string>>(() => new Set(without));
  const [on, setOn] = useState<ReadonlySet<string>>(new Set());
  const [plans, setPlans] = useState<ReadonlyMap<string, PlannedHost>>(new Map());
  const [error, setError] = useState<string | null>(null);
  const [unknownOpen, setUnknownOpen] = useState(false);
  const kindOf = (id: string) => chosenKinds.get(id) ?? guessed.get(id);

  // Rows keep their place when a kind is chosen.
  const known = hosts.filter((h) => guessed.has(h.id));
  const unknown = hosts.filter((h) => !guessed.has(h.id));
  const openUnknown = unknownOpen || (known.length === 0 && unknown.length > 0 && !all);

  // Address and user are looked up for hosts that can be chosen, not for all.
  const wanted = hosts.filter((h) => kindOf(h.id) && !plans.has(h.id)).map((h) => h.id);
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
  // Two entries of the same device: the second stays without a tick.
  const single = ready.filter((h) => !again.has(h.id));
  const allOn = single.length > 0 && single.every((h) => isOn(h.id));
  const toggleAll = () => {
    const ids = (allOn ? ready : single).map((h) => h.id);
    setOn((prev) => (allOn ? new Set() : new Set([...prev, ...ids])));
    setOff((prev) => (allOn ? new Set([...prev, ...ids]) : new Set([...prev].filter((id) => !ids.includes(id)))));
  };
  const setKind = (list: TreeNode[], kind: string) =>
    setChosenKinds((prev) => {
      const next = new Map(prev);
      for (const host of list) {
        if (kind) next.set(host.id, kind as Kind);
        else next.delete(host.id);
      }
      return next;
    });
  const commands = [...new Set(chosen.map((h) => kindOf(h.id)!))];

  function start() {
    onGo(
      chosen.map((h) => {
        const { id, host, port, username } = plans.get(h.id)!;
        return { id, host, port, username, kind: kindOf(id)! };
      }),
      new Map(hosts.map((h) => [h.id, h.name])),
    );
  }

  const kindSelect = (value: string, label: string, onChange: (kind: string) => void, empty: string) => (
    <select className={`${input} shrink-0 text-xs`} style={{ width: "10rem", paddingBlock: "0.125rem" }} aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
      {(!value || empty) && <option value="">{empty || t("config.choose_kind")}</option>}
      {kinds.map((kind) => (
        <option key={kind.id} value={kind.id}>
          {kind.title}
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
        {kindSelect(kind ?? "", t("config.kind_of", { name: host.name }), (next) => setKind([host], next), guessed.has(host.id) ? "" : t("config.choose_kind"))}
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
          <button type="button" data-config-go className={primary} disabled={chosen.length === 0 || wanted.length > 0} onClick={(e) => e.detail <= 1 && start()}>
            {go(chosen.length)}
          </button>
        </>
      }
    >
      {(picker || ready.length > 2) && (
        <div className="flex shrink-0 items-center gap-3">
          <div className="min-w-0 flex-1">{picker}</div>
          {ready.length > 2 && (
            <button type="button" data-plan-all className={`${quiet} shrink-0`} onClick={toggleAll}>
              {t(allOn ? "scope.tick_none" : "scope.tick_all")}
            </button>
          )}
        </div>
      )}
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto rounded-lg border border-slate-800 text-xs" data-config-plan>
        {known.length > 0 && <ul className="py-1">{known.map(row)}</ul>}
        {hosts.length === 0 && <p className="p-3 text-slate-500">{empty ?? t("config.no_hosts")}</p>}
        {known.length === 0 && all && hosts.length > 0 && <p className="p-3 text-slate-500">{t("config.none_known")}</p>}
        {unknown.length > 0 && (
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
      {commands.length > 0 && (
        <div className="max-h-32 shrink-0 overflow-y-auto text-xs leading-relaxed text-slate-500" data-config-commands>
          {t("config.sent")}{" "}
          {commands.map((kind, n) => (
            <span key={kind}>
              {n > 0 && ", "}
              {kinds.find((k) => k.id === kind)?.title}{" "}
              {commandsOf(kind).map((command) => (
                <code key={command} className="mr-1 rounded bg-slate-800 px-1 text-slate-300">{command}</code>
              ))}
            </span>
          ))}
        </div>
      )}
    </Frame>
  );
}
