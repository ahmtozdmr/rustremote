import { useCallback, useEffect, useState, type FormEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, type TreeNode } from "../api";
import { t } from "../i18n";
import { protocolTag } from "../serial";
import type { TeamHost, TeamState } from "../team";
import CopyButton from "./CopyButton";

interface Props {
  node: TreeNode;
  /** Name of the list. */
  list: string;
  /** Changes when the lists were read again. */
  revision: unknown;
  onState: (state: TeamState) => void;
  /** What this person can do with it; null = nothing. */
  right: "edit" | "propose" | null;
  /** Open the editor; missing on the list itself. */
  onEdit?: () => void;
}

const field = "w-full rounded border border-slate-700 bg-slate-950 px-2 py-1 outline-none focus:border-sky-500";
const button = "rounded-md border border-slate-700 px-2.5 py-1 hover:bg-slate-800 disabled:opacity-50";

/** Properties of a host or folder of a team list, and one's own login for it. */
export default function TeamPanel({ node, list, revision, onState, right, onEdit }: Props) {
  const [host, setHost] = useState<TeamHost | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [keyPath, setKeyPath] = useState("");
  const [changed, setChanged] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (node.isFolder) return;
    try {
      const next = await api.teamHostGet(node.id);
      setHost(next);
      return next;
    } catch (err) {
      setError(errorText(err));
    }
  }, [node.id, node.isFolder]);
  const reset = (next: TeamHost | undefined) => {
    if (!next) return;
    setUsername(next.username);
    setPassword("");
    setKeyPath(next.keyPath ?? "");
    setChanged(false);
  };
  useEffect(() => {
    let there = true;
    void load().then((next) => there && !changed && reset(next));
    return () => {
      there = false;
    };
    // What is being typed stays when the lists are read again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [load, revision]);

  async function act(work: () => Promise<TeamState | void>) {
    setBusy(true);
    setError(null);
    try {
      const state = await work();
      reset(await load());
      if (state) onState(state);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  const type = (set: (text: string) => void) => (e: { target: { value: string } }) => {
    set(e.target.value);
    setChanged(true);
  };

  async function pickKey() {
    const picked = await open({ multiple: false, directory: false });
    if (typeof picked !== "string") return;
    setKeyPath(picked);
    setChanged(true);
  }

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void act(() => api.teamSetLogin(node.id, username, password || null, keyPath || null));
  };

  const address = node.protocol === "web" || !node.port ? node.host : `${node.host}:${node.port}`;
  const login = host?.login;
  return (
    <div data-team-panel={node.id} className="h-full space-y-3 overflow-y-auto p-3 text-xs">
      <p className="text-slate-400">{t(node.isFolder ? "team.managed_folder" : "team.managed", { name: list })}</p>
      {right && onEdit && (
        <button type="button" data-team-edit className={button} onClick={onEdit}>
          {t(right === "edit" ? "team.edit" : "team.propose_edit")}
        </button>
      )}
      {!node.isFolder && (
        <p className="flex items-center gap-2 text-sm">
          <span className="rounded bg-slate-700/60 px-1 text-[10px] font-semibold uppercase leading-4 text-slate-300">{protocolTag(node.protocol)}</span>
          <span className="select-text break-all">{address}</span>
          {node.host && <CopyButton text={node.host} />}
        </p>
      )}
      {host?.description && <p className="select-text whitespace-pre-wrap text-slate-300">{host.description}</p>}
      {host?.firstAddress && (
        <div data-team-first-use className="space-y-2 rounded-md border border-amber-700 bg-amber-950/30 p-2 text-amber-200">
          <p className="whitespace-pre-line">{t("team.first_use", { addr: host.firstAddress })}</p>
          <button type="button" disabled={busy} className="rounded-md border border-amber-700 px-2.5 py-1 hover:bg-amber-900/40" onClick={() => void act(() => api.teamAcceptAddress(node.id))}>
            {t("team.first_use_accept")}
          </button>
        </div>
      )}
      {host?.oldAddress && (
        <div className="space-y-2 rounded-md border border-amber-700 bg-amber-950/30 p-2 text-amber-200">
          <p className="whitespace-pre-line">{t("team.address_changed", { old: host.oldAddress, new: address ?? "" })}</p>
          <button type="button" disabled={busy} className="rounded-md border border-amber-700 px-2.5 py-1 hover:bg-amber-900/40" onClick={() => void act(() => api.teamAcceptAddress(node.id))}>
            {t("team.address_accept")}
          </button>
        </div>
      )}
      {login?.kind === "domain" && node.protocol !== "serial" &&
        (host?.domainReady ? <p>{t("team.login_domain", { domain: login.domain })}</p> : <p className="text-amber-400">{t("team.login_domain_missing", { domain: login.domain })}</p>)}
      {host?.shared && (
        <div data-shared-login className="space-y-1">
          <p>{t("shared.uses", { name: host.shared.name, user: host.shared.username || "–" })}</p>
          {host.shared.problem ? (
            <p className="whitespace-pre-line text-amber-400">{errorText({ code: host.shared.problem, message: host.shared.problem, name: host.shared.name, days: host.shared.days })}</p>
          ) : (
            <p className="text-slate-500">{t("shared.uses_hint")}</p>
          )}
        </div>
      )}
      {login?.kind === "own" && node.protocol !== "serial" && (
        <form className="space-y-2" onSubmit={submit}>
          <p className="font-semibold">{t("team.login_own")}</p>
          <input className={field} autoComplete="off" spellCheck={false} aria-label={t("team.user")} placeholder={login.username || t("team.user")} value={username} onChange={type(setUsername)} />
          <input
            type="password"
            autoComplete="off"
            className={field}
            aria-label={t("team.password")}
            placeholder={host?.hasPassword ? `•••••• (${t("team.password_kept")})` : t("team.password")}
            value={password}
            onChange={type(setPassword)}
          />
          {(node.protocol === "ssh" || node.protocol === "sftp") && (
            <span className="flex gap-2">
              <input className={field} autoComplete="off" spellCheck={false} aria-label={t("team.key")} placeholder={t("team.key")} value={keyPath} onChange={type(setKeyPath)} />
              <button type="button" className={button} onClick={() => void pickKey()}>
                {t("team.pick")}
              </button>
            </span>
          )}
          <div className="flex flex-wrap gap-2">
            <button type="submit" disabled={busy || !changed} className="rounded-md bg-sky-700 px-3 py-1 text-white hover:bg-sky-600 disabled:opacity-50">
              {t("team.save")}
            </button>
            {(host?.hasPassword || host?.username || host?.keyPath) && (
              <button type="button" disabled={busy} className={button} onClick={() => void act(() => api.teamClearLogin(node.id))}>
                {t("team.login_clear")}
              </button>
            )}
          </div>
          <p className="text-slate-500">{t("team.login_own_hint")}</p>
        </form>
      )}
      {error && <p className="whitespace-pre-line text-red-400">{error}</p>}
    </div>
  );
}
