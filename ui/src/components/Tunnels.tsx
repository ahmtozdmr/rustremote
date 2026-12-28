import { useEffect, useState } from "react";
import { api, errorText, formatBytes, type TreeNode, type Tree, type Tunnel } from "../api";
import { canRun } from "../bulkRun";
import { useEscape, useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t, useLang } from "../i18n";
import { searchNodes } from "../search";
import { localAddress, readPort, suggestPort, targetAddress, tunnelName } from "../tunnels";
import { answerTunnel, closeTunnel, deleteTunnel, leaveTunnels, loadTunnels, openTunnel, saveTunnel, useTunnels, type LiveTunnel, type TunnelAsk } from "../tunnelStore";
import AddHost from "./AddHost";
import { plain, primary, quiet } from "./BulkCommand";
import CopyButton from "./CopyButton";
import LoginQuestions from "./LoginQuestions";
import Movable from "./Movable";
import PasswordPrompt from "./PasswordPrompt";
import ServerIdentityPrompt from "./ServerIdentityPrompt";
import { input } from "./settingsForm";

const CHOICES = 8;
/** The SSH server itself. */
const SERVER_ITSELF = "127.0.0.1";

interface Draft {
  /** Null = a new one. */
  id: string | null;
  via: string | null;
  host: string;
  port: string;
  /** Null = the suggested one. */
  localPort: string | null;
  name: string;
}

const newDraft = (via: string | null): Draft => ({ id: null, via, host: SERVER_ITSELF, port: "", localPort: null, name: "" });
const draftOf = (tunnel: Tunnel): Draft => ({ id: tunnel.id, via: tunnel.via, host: tunnel.host, port: String(tunnel.port), localPort: String(tunnel.local_port), name: tunnel.name });

/** Ports of this computer that lead through an SSH server to an address behind it. */
export default function Tunnels({ nodes, start, onTree, onClose }: { nodes: TreeNode[]; /** SSH host for a new one. */ start: string | null; onTree: (tree: Tree) => void; onClose: () => void }) {
  useLang();
  const { saved, live } = useTunnels();
  const [draft, setDraft] = useState<Draft | null>(start ? newDraft(start) : null);
  const [error, setError] = useState<string | null>(null);
  const close = () => {
    leaveTunnels();
    onClose();
  };
  useLayer(ESC.dialog, close);
  useEffect(() => {
    loadTunnels().catch((err) => setError(errorText(err)));
  }, []);

  const list = saved ?? [];
  const shown = draft ?? (saved?.length === 0 ? newDraft(null) : null);
  const asking = list.find((tunnel) => live[tunnel.id]?.ask);
  const hostOf = (id: string | null) => nodes.find((node) => node.id === id);

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <Movable role="dialog" aria-label={t("tunnel.title")} data-tunnels className="flex max-h-[86vh] w-[min(46rem,94vw)] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">{t("tunnel.title")}</h2>
        <p className="text-slate-400">{t("tunnel.intro")}</p>
        {error && <p role="alert" className="select-text whitespace-pre-line text-red-400">{error}</p>}
        {list.length > 0 && (
          <ul className="min-h-0 flex-1 divide-y divide-slate-800 overflow-y-auto rounded-lg border border-slate-800">
            {list.map((tunnel) => (
              <Row
                key={tunnel.id}
                tunnel={tunnel}
                live={live[tunnel.id]}
                via={hostOf(tunnel.via)}
                onEdit={() => setDraft(draftOf(tunnel))}
                onDelete={() => {
                  setError(null);
                  if (draft?.id === tunnel.id) setDraft(null);
                  deleteTunnel(tunnel.id).catch((err) => setError(errorText(err)));
                }}
              />
            ))}
          </ul>
        )}
        {shown && <Editor key={shown.id ?? "new"} start={shown} tunnels={list} nodes={nodes} onDone={() => setDraft(null)} onCancel={list.length > 0 ? () => setDraft(null) : null} />}
        <div className="flex items-center gap-2">
          <p className="mr-auto text-xs text-slate-500">{Object.keys(live).length > 0 && t("tunnel.goes_on")}</p>
          {!shown && saved && <button type="button" data-tunnel-new className={plain} onClick={() => setDraft(newDraft(null))}>{t("tunnel.new")}</button>}
          <button type="button" className={quiet} onClick={close}>{t("common.close")}</button>
        </div>
      </Movable>
      {asking && <Ask key={asking.id} tunnel={asking} ask={live[asking.id]!.ask!} server={hostOf(asking.via)?.name ?? ""} onTree={onTree} />}
    </div>
  );
}

function stateText(tunnel: Tunnel, live: LiveTunnel): { text: string; color: string } {
  if (live.state === "opening") return { text: t("tunnel.opening"), color: "text-sky-300" };
  if (live.state === "lost") return { text: t("tunnel.lost"), color: "text-red-400" };
  if (live.state === "failed") return { text: errorText(live.error), color: "text-red-400" };
  if (live.problem) return { text: t(live.problem === "denied" ? "error.tunnel_denied" : "tunnel.unreachable", { address: targetAddress(tunnel) }), color: "text-amber-400" };
  return { text: t("tunnel.open_state", { n: live.connections, size: formatBytes(live.bytes) }), color: "text-emerald-400" };
}

function Row({ tunnel, live, via, onEdit, onDelete }: { tunnel: Tunnel; live: LiveTunnel | undefined; via: TreeNode | undefined; onEdit: () => void; onDelete: () => void }) {
  const [sure, setSure] = useState(false);
  const running = live?.state === "open" || live?.state === "opening";
  const said = live && stateText(tunnel, live);
  const small = "shrink-0 rounded px-2 py-0.5 text-xs text-slate-400 hover:bg-slate-800 hover:text-slate-200 disabled:opacity-40";
  return (
    <li className="space-y-0.5 px-3 py-2" data-tunnel={live?.state ?? "closed"}>
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium">{tunnelName(tunnel)}</span>
        <code className={`select-text ${live?.state === "open" ? "text-slate-200" : "text-slate-500"}`} data-tunnel-address>{localAddress(tunnel)}</code>
        <CopyButton text={localAddress(tunnel)} />
        {running ? (
          <button type="button" data-tunnel-close className={`${plain} !py-1`} onClick={() => closeTunnel(tunnel.id)}>{t("tunnel.close")}</button>
        ) : (
          <button type="button" data-tunnel-open className={`${primary} !px-3 !py-1`} disabled={!via} onClick={() => void openTunnel(tunnel.id)}>{t("tunnel.open")}</button>
        )}
      </div>
      <div className="flex items-center gap-1 text-xs text-slate-500">
        <span className={`min-w-0 flex-1 truncate ${via ? "" : "text-amber-400"}`}>{via ? t("tunnel.route", { server: via.name, address: targetAddress(tunnel) }) : t("tunnel.no_server")}</span>
        <button type="button" className={small} disabled={running} onClick={onEdit}>{t("tunnel.edit")}</button>
        <button type="button" data-tunnel-delete className={`${small} ${sure ? "!text-red-400" : ""}`} onBlur={() => setSure(false)} onClick={() => (sure ? onDelete() : setSure(true))}>
          {t(sure ? "tunnel.delete_sure" : "tunnel.delete")}
        </button>
      </div>
      {said && <p role="status" className={`select-text whitespace-pre-line text-xs ${said.color}`}>{said.text}</p>}
    </li>
  );
}

function Editor({ start, tunnels, nodes, onDone, onCancel }: { start: Draft; tunnels: Tunnel[]; nodes: TreeNode[]; onDone: () => void; onCancel: (() => void) | null }) {
  const [draft, setDraft] = useState(start);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const change = (part: Partial<Draft>) => setDraft((old) => ({ ...old, ...part }));
  const via = nodes.find((node) => node.id === draft.via);
  const port = readPort(draft.port);
  const suggested = port ? suggestPort(port, tunnels.filter((tunnel) => tunnel.id !== draft.id)) : null;
  const localPort = draft.localPort === null ? suggested : readPort(draft.localPort);

  async function save(e: React.FormEvent) {
    e.preventDefault();
    if (!via || !port || !localPort || busy) return;
    const id = draft.id ?? crypto.randomUUID();
    setBusy(true);
    setError(null);
    try {
      await saveTunnel({ id, name: draft.name, via: via.id, host: draft.host, port, local_port: localPort });
      onDone();
      if (!draft.id) void openTunnel(id);
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  const label = "pt-1.5";
  return (
    <form className="space-y-3 rounded-lg border border-slate-800 p-3" data-tunnel-form onSubmit={(e) => void save(e)}>
      <div className="grid grid-cols-[9rem_1fr] items-start gap-x-4 gap-y-2.5">
        <span className={label}>{t("tunnel.server")}</span>
        {via ? (
          <div className="flex items-center gap-2">
            <span className="min-w-0 truncate py-1.5" data-tunnel-server>{via.name} <span className="text-xs text-slate-500">{via.host}</span></span>
            <button type="button" className="shrink-0 text-xs text-sky-400 hover:underline" onClick={() => change({ via: null })}>{t("tunnel.other_server")}</button>
          </div>
        ) : (
          <AddHost
            name="tunnel-host"
            label={t("tunnel.pick_server")}
            autoFocus
            none={t("tunnel.no_match")}
            choicesFor={(typed) => searchNodes(nodes, typed).filter(canRun).slice(0, CHOICES).map((node) => ({ key: node.id, label: node.name, detail: node.host ?? "", value: node.id, known: false }))}
            onAdd={(id) => change({ via: id })}
          />
        )}
        <label htmlFor="tunnel-address" className={label}>{t("tunnel.target")}</label>
        <div>
          <div className="flex gap-2">
            <input id="tunnel-address" className={`${input} font-mono`} value={draft.host} spellCheck={false} onChange={(e) => change({ host: e.target.value })} />
            <input data-tunnel-port aria-label={t("tunnel.target_port")} className={`${input} !w-24 shrink-0 font-mono`} inputMode="numeric" autoFocus={!!via} placeholder="5432" value={draft.port} onChange={(e) => change({ port: e.target.value })} />
          </div>
          <p className="mt-1 text-xs text-slate-500">{t("tunnel.target_hint")}</p>
        </div>
        <label htmlFor="tunnel-local" className={label}>{t("tunnel.local")}</label>
        <div className="flex items-center gap-2">
          <span className="font-mono text-slate-500">{SERVER_ITSELF}:</span>
          <input id="tunnel-local" className={`${input} !w-24 font-mono`} inputMode="numeric" placeholder="15432" value={draft.localPort ?? suggested ?? ""} onChange={(e) => change({ localPort: e.target.value })} />
        </div>
        <label htmlFor="tunnel-name" className={label}>{t("tunnel.name")}</label>
        <input id="tunnel-name" className={input} value={draft.name} maxLength={80} placeholder={t("tunnel.name_hint")} onChange={(e) => change({ name: e.target.value })} />
      </div>
      {error && <p role="alert" className="select-text text-red-400">{error}</p>}
      <div className="flex justify-end gap-2">
        {onCancel && <button type="button" className={quiet} onClick={onCancel}>{t("common.cancel_btn")}</button>}
        <button type="submit" data-tunnel-save className={primary} disabled={!via || !draft.host.trim() || !port || !localPort || busy}>{t(draft.id ? "tunnel.save" : "tunnel.add")}</button>
      </div>
    </form>
  );
}

/** What the SSH server or the vault needs before the tunnel opens. */
function Ask({ tunnel, ask, server, onTree }: { tunnel: Tunnel; ask: TunnelAsk; server: string; onTree: (tree: Tree) => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const cancel = () => (ask.kind === "question" ? answerTunnel(tunnel.id, null) : closeTunnel(tunnel.id));
  useEscape(ESC.menu, cancel);

  if (ask.kind === "identity") {
    const { host, port, fingerprint } = ask.error;
    const trust = async () => {
      if (!host || !port || !fingerprint) return;
      try {
        await api.trustHost(host, port, fingerprint);
        void openTunnel(tunnel.id);
      } catch (err) {
        setProblem(errorText(err));
      }
    };
    return <ServerIdentityPrompt error={ask.error} problem={problem} onTrust={() => void trust()} onCancel={cancel} />;
  }
  return (
    <div data-ask className="absolute inset-0 z-20 flex items-center justify-center bg-black/60">
      <div className="absolute top-10 flex items-center gap-3 rounded-lg border border-slate-700 bg-slate-900 px-4 py-2 text-sm">
        <span>{t("tunnel.login_at", { server })}</span>
        <button type="button" className="rounded px-2 py-0.5 text-slate-400 hover:bg-slate-800" onClick={cancel}>{t("common.cancel")}</button>
      </div>
      {ask.kind === "question" ? (
        <LoginQuestions key={ask.question.id} question={ask.question} focus onAnswer={(answers) => answerTunnel(tunnel.id, answers)} />
      ) : (
        <PasswordPrompt target={{ kind: "node", id: tunnel.via }} missing={ask.missing} onTree={onTree} onDone={(login) => void openTunnel(tunnel.id, login)} />
      )}
    </div>
  );
}
