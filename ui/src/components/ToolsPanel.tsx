import type { CommandLibrary, Target } from "../api";
import { t } from "../i18n";
import type { CommandValues } from "../commands";
import type { PackChoices } from "../packs";
import CommandPanel, { type CommandTarget } from "./CommandPanel";
import { IpCalcForm } from "./IpCalc";
import NetTools, { type NetTool } from "./NetTools";
import { PortTestForm } from "./PortTest";
import { QuickConnectForm } from "./QuickConnect";
import type { SendResult } from "./TerminalView";

export interface BroadcastState {
  on: boolean;
  scope: "all" | "group";
  mirror: boolean;
  text: string;
}

/** A connected SSH tab in the chosen scope. */
export interface BroadcastTab {
  key: string;
  title: string;
  address: string;
  /** Commands go to it. */
  on: boolean;
}

interface Props {
  broadcast: BroadcastState;
  broadcastTabs: BroadcastTab[];
  onPick: (key: string) => void;
  /** Switch every listed tab on or off. */
  onPickAll: (on: boolean) => void;
  onBroadcast: (patch: Partial<BroadcastState>) => void;
  onSend: () => void;
  onConnect: (target: Extract<Target, { kind: "adhoc" }>, title: string) => void;
  library: CommandLibrary;
  onLibrary: (library: CommandLibrary) => void;
  /** Connected terminal in front, for the command vault. */
  commandTarget: CommandTarget | null;
  /** Run a command of the vault on several hosts. */
  onMany: (command: { text: string; values: CommandValues; risky: boolean }) => void;
  commandPick: { id: string } | null;
  onCommand: (text: string, run: boolean) => SendResult | Promise<SendResult>;
  packChoices: PackChoices;
  onPackChoices: (next: PackChoices) => void;
  netTools: NetTool[];
  /** Ask a firewall about a port that timed out. */
  onFirewall: (host: string, port: number) => void;
}

const heading = "mb-2 text-[11px] uppercase tracking-wide text-slate-500";

/** Sidebar "Tools" view: quick connect, broadcast and the command vault. */
export default function ToolsPanel({
  broadcast,
  broadcastTabs,
  onPick,
  onPickAll,
  onBroadcast,
  onSend,
  onConnect,
  library,
  onLibrary,
  commandTarget,
  onMany,
  commandPick,
  onCommand,
  packChoices,
  onPackChoices,
  netTools,
  onFirewall,
}: Props) {
  const targetCount = broadcastTabs.filter((tab) => tab.on).length;
  return (
    <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-3 text-sm">
      <section>
        <h2 className={heading}>{t("app.quick")}</h2>
        <QuickConnectForm stacked onConnect={onConnect} />
      </section>
      <section className="border-t border-slate-800 pt-4">
        <h2 className={heading}>{t("calc.title")}</h2>
        <IpCalcForm />
      </section>
      <section className="border-t border-slate-800 pt-4">
        <h2 className={heading}>{t("port.title")}</h2>
        <PortTestForm onFirewall={onFirewall} />
      </section>
      <section className="border-t border-slate-800 pt-4">
        <h2 className={heading}>{t("nettools.title")}</h2>
        <NetTools tools={netTools} />
      </section>
      <section className="border-t border-slate-800 pt-4">
        <h2 className={heading}>{t("broadcast.button")}</h2>
        <label className="flex items-center gap-2" title={t("broadcast.toggle_title")}>
          <input type="checkbox" checked={broadcast.on} onChange={(e) => onBroadcast({ on: e.target.checked })} />
          {t("broadcast.enable")}
        </label>
        {broadcast.on && (
          <div className="mt-3 space-y-2 rounded-md border border-red-500/60 p-2">
            <span className="inline-block rounded bg-red-600 px-1.5 py-0.5 text-xs font-semibold text-white">
              {t("broadcast.badge", { n: targetCount })}
            </span>
            <select
              className="w-full rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none"
              aria-label={t("broadcast.scope")}
              value={broadcast.scope}
              onChange={(e) => onBroadcast({ scope: e.target.value as "all" | "group" })}
            >
              <option value="all">{t("broadcast.scope_all")}</option>
              <option value="group">{t("broadcast.scope_group")}</option>
            </select>
            {broadcastTabs.length === 0 && <p className="text-xs text-slate-500">{t("broadcast.no_tabs")}</p>}
            {broadcastTabs.length > 0 && (
              <div role="group" aria-label={t("broadcast.tabs")} className="rounded-md border border-slate-700 text-xs">
                <div className="flex gap-3 border-b border-slate-800 px-2 py-1 text-sky-400">
                  <button type="button" className="hover:underline" onClick={() => onPickAll(true)}>
                    {t("broadcast.pick_all")}
                  </button>
                  <button type="button" className="hover:underline" onClick={() => onPickAll(false)}>
                    {t("broadcast.pick_none")}
                  </button>
                </div>
                <div className="max-h-40 overflow-y-auto py-1">
                  {broadcastTabs.map((tab) => (
                    <label key={tab.key} className="flex cursor-pointer items-center gap-2 px-2 py-0.5 hover:bg-slate-800" title={[tab.title, tab.address].filter(Boolean).join("\n")}>
                      <input type="checkbox" checked={tab.on} onChange={() => onPick(tab.key)} />
                      <span className={`truncate ${tab.on ? "" : "text-slate-500"}`}>{tab.title}</span>
                      <span className="ml-auto max-w-[50%] shrink-0 truncate pl-1 text-[11px] text-slate-500">{tab.address}</span>
                    </label>
                  ))}
                </div>
              </div>
            )}
            <input
              className="w-full rounded-md border border-slate-700 bg-slate-950 px-2 py-1 font-mono text-xs outline-none focus:border-red-500"
              aria-label={t("broadcast.placeholder")}
              placeholder={t("broadcast.placeholder")}
              value={broadcast.text}
              onChange={(e) => onBroadcast({ text: e.target.value })}
              onKeyDown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                onSend();
              }}
            />
            <label className="flex items-center gap-2 text-xs text-slate-400" title={t("broadcast.mirror_title")}>
              <input type="checkbox" checked={broadcast.mirror} onChange={(e) => onBroadcast({ mirror: e.target.checked })} />
              {t("broadcast.mirror")}
            </label>
            <button
              type="button"
              className="w-full rounded-md bg-red-600 py-1 text-xs font-medium text-white hover:bg-red-500 disabled:opacity-50"
              disabled={targetCount === 0 || !broadcast.text.trim()}
              onClick={onSend}
            >
              {t("broadcast.send")}
            </button>
          </div>
        )}
      </section>
      <section className="-mx-3 h-[32rem] border-t border-slate-800">
        <CommandPanel library={library} onLibrary={onLibrary} target={commandTarget} onSend={onCommand} onMany={onMany} pick={commandPick} packChoices={packChoices} onPackChoices={onPackChoices} />
      </section>
    </div>
  );
}
