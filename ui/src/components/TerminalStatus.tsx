import { useEffect, useState } from "react";
import type { TreeNode } from "../api";
import { hostsAt, macForms, type Address } from "../address";
import { STATUS_COMMANDS, unsavedKey, type ConfirmStep, type Rollback, type Unsaved } from "../deviceWatch";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { useMaker } from "../makers";
import type { PasteState } from "../safePaste";
import Movable from "./Movable";
import ContextMenu, { type MenuItem } from "./ContextMenu";

function useNow(on: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!on) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, [on]);
  return now;
}

function clock(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

/** Whether the time is over although the device has said nothing. */
const isOver = (r: Rollback, now: number) => (r.state === "running" || r.state === "sent") && r.until <= now;
const stateText = (r: Rollback, now: number) => t(isOver(r, now) ? "rollback.state.expired" : `rollback.state.${r.state}`, { device: r.device });

interface Props {
  /** A paste of any tab, the active one first. */
  paste: { title: string; state: PasteState; onOpen: () => void } | null;
  /** The countdown of any tab that ends first. */
  rollback: { rollback: Rollback; onOpen: () => void } | null;
  /** Changes of the active tab. */
  unsaved: Unsaved | null;
  /** What is selected in the active terminal. */
  address: Address | null;
  addressItems: (address: Address) => (MenuItem | "separator")[];
  nodes: TreeNode[];
}

const chip = "shrink-0 rounded px-1.5 leading-4 tabular-nums hover:brightness-125";

/** What a terminal has to say in the status bar: only what is going on right now. */
export default function TerminalStatus({ paste, rollback, unsaved, address, addressItems, nodes }: Props) {
  const [menu, setMenu] = useState<{ anchor: HTMLElement; x: number; y: number; address: Address } | null>(null);
  const maker = useMaker(address?.kind === "mac" ? address.mac : null);
  const now = useNow(rollback !== null);
  const r = rollback?.rollback;
  const live = r && (r.state === "running" || r.state === "sent") && !isOver(r, now);
  const host = address?.kind === "ip" ? hostsAt(nodes, address.ip)[0] : undefined;
  const label = address?.kind === "mac" ? maker || macForms(address.mac)[0]! : address ? (host ? t("ip.listed", { name: host.name }) : (address.network ?? address.ip)) : "";
  return (
    <>
      {address && (
        <button
          type="button"
          data-address
          aria-haspopup="menu"
          className={`${chip} max-w-52 truncate bg-slate-800 text-slate-200`}
          title={t("mac.menu")}
          // Pressing it must not take the selection of the terminal away.
          onMouseDown={(e) => e.preventDefault()}
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            setMenu(menu ? null : { anchor: e.currentTarget, x: box.left, y: box.top - 4, address });
          }}
        >
          {label} ▾
        </button>
      )}
      {menu && <ContextMenu above anchor={menu.anchor} x={menu.x} y={menu.y} items={addressItems(menu.address)} onClose={() => setMenu(null)} />}
      {paste && (
        <button type="button" data-paste-chip className={`${chip} ${paste.state.hold ? "bg-amber-900 text-amber-200" : "bg-sky-900/60 text-sky-200"}`} title={paste.title} onClick={paste.onOpen}>
          {t(paste.state.hold ? "paste.chip_held" : "paste.chip", { done: Math.min(paste.state.done + 1, paste.state.lines.length), n: paste.state.lines.length })}
        </button>
      )}
      {rollback && r && (
        <button
          type="button"
          data-rollback={r.state}
          className={`${chip} font-semibold ${r.state === "confirmed" ? "bg-emerald-900 text-emerald-200" : live && r.until - now > 60_000 ? "bg-amber-900 text-amber-200" : "bg-red-900 text-red-200"}`}
          title={`${stateText(r, now)}\n${t("rollback.open")}`}
          onClick={rollback.onOpen}
        >
          {live ? t(r.state === "sent" ? "rollback.chip_sent" : "rollback.chip", { time: `${r.approx ? "~" : ""}${clock(r.until - now)}` }) : t(isOver(r, now) ? "rollback.chip_expired" : `rollback.chip_${r.state}`)}
        </button>
      )}
      {unsaved && (
        <span data-unsaved className="shrink-0 text-amber-400" title={t(unsavedKey(unsaved), { device: unsaved.device, command: unsaved.command })}>
          {t(`unsaved.chip_${unsaved.kind}`)}
        </span>
      )}
    </>
  );
}

/** Whether the prompt that waits now still belongs to a command that the dialog has shown. */
export function maySend(rollback: Rollback, terminal: { confirmStep: (rollback: Rollback) => ConfirmStep }, command: string): boolean {
  const step = terminal.confirmStep(rollback);
  const asks = /\b(show|display)\b/.test(command);
  return "command" in step ? asks || step.command === command : asks && (step.need === "config" || step.need === "exec");
}

interface RollbackProps {
  rollback: Rollback;
  /** Reads the prompt of the terminal. */
  step: () => ConfirmStep;
  /** Type the command and Enter. */
  onSend: (command: string) => void;
  onDismiss: () => void;
  onClose: () => void;
}

/** Before the confirmation is sent: which device, which command, how long there is. */
export function RollbackDialog({ rollback: r, step, onSend, onDismiss, onClose }: RollbackProps) {
  useLayer(ESC.dialog, onClose);
  const now = useNow(true);
  const next = step();
  const live = (r.state === "running" || r.state === "sent") && !isOver(r, now);
  const status = STATUS_COMMANDS[r.kind];
  const button = "rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-40";
  const canAsk = "command" in next || next.need === "config" || next.need === "exec";
  // Junos shows it from the configuration mode only with `run`.
  const query = status && r.kind === "junos" && "command" in next ? `run ${status}` : status && r.kind === "cisco" && "command" in next && next.command.startsWith("do ") ? `do ${status}` : status;
  return (
    <div className="fixed inset-0 z-30 flex items-start justify-center bg-black/50 pt-24" onMouseDown={onClose}>
      <Movable role="dialog" aria-label={t("rollback.title", { device: r.device })} onMouseDown={(e) => e.stopPropagation()} className="w-[30rem] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="font-semibold">{t("rollback.title", { device: r.device })}</h2>
        {live && (
          <p className={`text-3xl font-semibold tabular-nums ${r.until - now > 60_000 ? "text-amber-300" : "text-red-400"}`}>
            {r.approx && "~"}
            {clock(r.until - now)}
          </p>
        )}
        <p className="text-slate-300">{stateText(r, now)}</p>
        {live && r.approx && <p className="text-xs text-amber-400">{t(r.kind === "fortigate" ? "rollback.approx_forti" : "rollback.approx")}</p>}
        {live && r.kind === "cisco" && <p className="text-xs text-amber-400">{t("rollback.cisco")}</p>}
        {live && ("command" in next ? (
          <div className="space-y-1.5">
            <p className="text-slate-400">{t("rollback.will_send")}</p>
            <code className="block rounded bg-slate-950 px-2 py-1.5 text-sky-300">{next.command}</code>
            {(r.kind === "junos" || r.kind === "huawei") && <p className="text-xs text-slate-500">{t("rollback.all_changes")}</p>}
            {r.kind === "fortigate" && <p className="text-xs text-slate-500">{t("rollback.forti_after")}</p>}
          </div>
        ) : (
          <p className="text-amber-400">{t(`rollback.need.${next.need}`, { device: r.device })}</p>
        ))}
        <div className="flex flex-wrap justify-end gap-2 pt-1">
          <button type="button" className={`${button} mr-auto`} title={t("rollback.dismiss_hint")} onClick={onDismiss}>
            {t("rollback.dismiss")}
          </button>
          {query && r.state !== "confirmed" && (
            <button type="button" className={button} disabled={!canAsk} title={query} onClick={() => onSend(query)}>
              {t("rollback.ask")}
            </button>
          )}
          <button type="button" className={button} onClick={onClose}>
            {t("common.close")}
          </button>
          {live && (
            <button type="button" className="rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40" disabled={!("command" in next)} onClick={() => "command" in next && onSend(next.command)}>
              {t("rollback.confirm")}
            </button>
          )}
        </div>
      </Movable>
    </div>
  );
}
