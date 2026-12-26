import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorText, isAppError, type LocalFolder, type SmbCredentials, type Target } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { NOTHING, type FileEntry, type Picked } from "../fileList";
import { smbPlace, type Place } from "../filePlace";
import { t } from "../i18n";
import { dismissSmbCopy, smbCopy, smbSignIn, smbWindow, useSmbArrived, useSmbCopies } from "../smbCopyStore";
import { copyProblem, isServerRoot } from "../smbPath";
import ContextMenu, { type MenuItem } from "./ContextMenu";
import CopyButton from "./CopyButton";
import LocalPane from "./LocalPane";
import Movable from "./Movable";
import { SmbLoginDialog } from "./SmbDialogs";
import TransferList from "./TransferList";

/** A connected host whose shares can be opened. */
export interface SmbHost {
  /** Its address: tabs of one host are one entry. */
  key: string;
  title: string;
  target: Target;
}

interface Side {
  host: SmbHost;
  /** Null while signing in, and after a failure. */
  place: Place | null;
  error: string | null;
  /** The server wants a login that is not stored. */
  login: { username: string; domain: string } | null;
}

type Name = "left" | "right";
const OTHER: Record<Name, Name> = { left: "right", right: "left" };

interface PaneState {
  folder: LocalFolder | null;
  picked: Picked;
}
const EMPTY: PaneState = { folder: null, picked: NOTHING };

interface Props {
  hosts: SmbHost[];
  /** Host shown on the left at first. */
  start: string | null;
  showHidden: boolean;
  onClose: () => void;
}

/** Two servers side by side: files go from share to share, not to the disk of this computer. */
export default function SmbCopy({ hosts, start, showHidden, onClose }: Props) {
  const [sides, setSides] = useState<Record<Name, Side | null>>({ left: null, right: null });
  const [panes, setPanes] = useState<Record<Name, PaneState>>({ left: EMPTY, right: EMPTY });
  const [menu, setMenu] = useState<{ x: number; y: number; items: (MenuItem | "separator")[] } | null>(null);
  const transfers = useSmbCopies();
  const arrived = useSmbArrived();
  /** Only the answer for the host chosen last counts. */
  const turn = useRef({ left: 0, right: 0 });
  useLayer(ESC.dialog, onClose);
  useEffect(() => {
    smbWindow(true);
    return () => smbWindow(false);
  }, []);

  const setSide = useCallback((name: Name, side: Side | null) => setSides((now) => ({ ...now, [name]: side })), []);
  const setPane = useCallback((name: Name, change: Partial<PaneState>) => setPanes((now) => ({ ...now, [name]: { ...now[name], ...change } })), []);

  const choose = useCallback(
    async (name: Name, host: SmbHost | null) => {
      const mine = ++turn.current[name];
      setPane(name, EMPTY);
      setSide(name, host && { host, place: null, error: null, login: null });
      if (!host) return;
      try {
        const answer = await smbSignIn(host.target, null);
        if (turn.current[name] !== mine) return;
        if (answer.status === "opened") setSide(name, { host, place: smbPlace(answer.path), error: null, login: null });
        else setSide(name, { host, place: null, error: null, login: { username: answer.username ?? "", domain: answer.domain ?? "" } });
      } catch (err) {
        if (turn.current[name] !== mine) return;
        const refused = isAppError(err) && err.code === "smb_logon";
        setSide(name, { host, place: null, error: errorText(err), login: refused ? { username: "", domain: "" } : null });
      }
    },
    [setPane, setSide],
  );

  /** Throws on failure; the login window shows the error and stays open. */
  async function logIn(name: Name, host: SmbHost, creds: SmbCredentials) {
    const mine = turn.current[name];
    const answer = await smbSignIn(host.target, creds);
    if (turn.current[name] === mine && answer.status === "opened") setSide(name, { host, place: smbPlace(answer.path), error: null, login: null });
  }

  // The host the window was opened for; with two hosts the other one is meant as well.
  const begun = useRef(false);
  useEffect(() => {
    if (begun.current) return;
    begun.current = true;
    const left = hosts.find((host) => host.key === start);
    if (left) void choose("left", left);
    const rest = hosts.filter((host) => host !== left);
    if (left && rest.length === 1) void choose("right", rest[0]);
  }, [hosts, start, choose]);

  const chosenOf = (name: Name): FileEntry[] => (panes[name].folder?.entries ?? []).filter((entry) => panes[name].picked.paths.has(entry.path));

  /** What stands in the way of copying the selection of `from` to the other side. */
  function problem(from: Name): string | null {
    const [source, target] = [panes[from].folder, panes[OTHER[from]].folder];
    const [here, there] = [sides[from]?.place, sides[OTHER[from]]?.place];
    const chosen = chosenOf(from);
    if (!source || !target || !here || !there) return t("smbcopy.need_both");
    if (isServerRoot(here.id, source.path) || isServerRoot(there.id, target.path)) return t("smbcopy.need_folder");
    if (chosen.length === 0) return t("smbcopy.need_files");
    const why = copyProblem(source.path, chosen, target.path);
    return why && t(`smbcopy.${why}`);
  }

  function send(from: Name) {
    const [source, target] = [sides[from], sides[OTHER[from]]];
    const dir = panes[OTHER[from]].folder?.path;
    if (problem(from) || !source?.place || !target?.place || !dir) return;
    void smbCopy(chosenOf(from), source.place, target.place, dir, { from: source.host.title, to: target.host.title });
  }

  // A host stays in the list while it is shown, also after its tab was closed.
  const choices = useMemo(() => {
    const all = new Map(hosts.map((host) => [host.key, host]));
    for (const side of [sides.left, sides.right]) if (side && !all.has(side.host.key)) all.set(side.host.key, side.host);
    return [...all.values()];
  }, [hosts, sides]);

  function pane(name: Name) {
    const side = sides[name];
    const chooser = (
      <select
        data-smb-host={name}
        className="min-w-0 max-w-64 flex-1 rounded border border-slate-700 bg-slate-950 px-1.5 py-1 text-xs outline-none focus:border-sky-500"
        aria-label={t(name === "left" ? "smbcopy.left" : "smbcopy.right")}
        value={side?.host.key ?? ""}
        onChange={(e) => void choose(name, choices.find((host) => host.key === e.target.value) ?? null)}
      >
        <option value="">{t("smbcopy.choose")}</option>
        {choices.map((host) => (
          <option key={host.key} value={host.key}>
            {host.title === host.key ? host.title : `${host.title} (${host.key})`}
          </option>
        ))}
      </select>
    );
    if (side?.place)
      return (
        <LocalPane
          key={side.place.id}
          place={side.place}
          side={name}
          label={side.host.title}
          chooser={chooser}
          startDir={null}
          showHidden={showHidden}
          picked={panes[name].picked}
          onPicked={(picked) => setPane(name, { picked })}
          onFolder={(folder) => setPane(name, { folder })}
          changed={arrived}
          onMenu={(x, y, _entry, newFolder, refresh) => {
            const root = isServerRoot(side.place!.id, panes[name].folder?.path ?? side.place!.id);
            const why = problem(name);
            setMenu({
              x,
              y,
              items: [
                { label: t("smbcopy.copy_over"), disabled: why !== null, hint: why ?? undefined, run: () => send(name) },
                "separator",
                { label: t("sftp.new_folder"), disabled: root, run: newFolder },
                { label: t("sftp.refresh"), run: refresh },
              ],
            });
          }}
          onDropRemote={() => send(OTHER[name])}
        />
      );
    return (
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex items-center border-b border-slate-800 p-1.5">{chooser}</div>
        <div className="flex-1 overflow-y-auto p-4 text-xs text-slate-400">
          {!side && <p>{t(choices.length === 0 ? "smbcopy.no_hosts" : "smbcopy.choose_hint")}</p>}
          {side && !side.error && !side.login && <p role="status">{t("smb.connecting")}</p>}
          {side?.error && (
            <div role="alert" className="flex items-start gap-1 text-red-300">
              <p className="min-w-0 flex-1 select-text whitespace-pre-wrap break-words">{side.error}</p>
              <CopyButton text={side.error} />
            </div>
          )}
          {side && (side.error || side.login) && (
            <button type="button" className="mt-3 rounded-md border border-slate-700 px-3 py-1 text-slate-200 hover:bg-slate-800" onClick={() => void choose(name, side.host)}>
              {t("smbcopy.again")}
            </button>
          )}
        </div>
      </div>
    );
  }

  const arrow = (from: Name) => {
    const why = problem(from);
    return (
      <button
        type="button"
        data-smb-send={from}
        className="rounded-md bg-sky-600 px-2.5 py-2 text-base font-medium leading-none text-white hover:bg-sky-500 disabled:bg-slate-800 disabled:text-slate-500"
        disabled={why !== null}
        title={why ?? t("smbcopy.copy_over")}
        aria-label={t(from === "left" ? "smbcopy.to_right" : "smbcopy.to_left")}
        onClick={() => send(from)}
      >
        {from === "left" ? "\u2192" : "\u2190"}
      </button>
    );
  };

  const asking = (["left", "right"] as const).find((name) => sides[name]?.login);
  const asked = asking && sides[asking];
  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/50 p-4" onMouseDown={onClose}>
      <Movable
        role="dialog"
        aria-label={t("smbcopy.title")}
        onMouseDown={(e) => e.stopPropagation()}
        className="flex h-[min(44rem,92vh)] w-[min(72rem,96vw)] flex-col rounded-xl border border-slate-700 bg-slate-900 text-sm"
      >
        <div className="flex shrink-0 items-start gap-2 border-b border-slate-800 px-4 py-3">
          <h2 className="min-w-0 flex-1 font-semibold">
            {t("smbcopy.title")}
            <span className="block text-xs font-normal text-slate-500">{t("smbcopy.hint")}</span>
          </h2>
          <button type="button" className="rounded px-1.5 text-slate-400 hover:bg-slate-800" title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        </div>
        <div className="flex min-h-0 flex-1">
          {pane("left")}
          <div className="flex shrink-0 flex-col justify-center gap-2 border-x border-slate-800 px-1.5">
            {arrow("left")}
            {arrow("right")}
          </div>
          {pane("right")}
        </div>
        <TransferList transfers={transfers} onDismiss={dismissSmbCopy} />
      </Movable>
      {menu && (
        // Its press must not close the window.
        <div onMouseDown={(e) => e.stopPropagation()}>
          <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />
        </div>
      )}
      {asking && asked?.login && (
        <div onMouseDown={(e) => e.stopPropagation()}>
          <SmbLoginDialog
            key={`${asking} ${asked.host.key}`}
            title={asked.host.title}
            username={asked.login.username}
            domain={asked.login.domain}
            onLogin={(creds) => logIn(asking, asked.host, creds)}
            onClose={() => setSide(asking, { ...asked, login: null, error: asked.error ?? t("smbcopy.no_login") })}
          />
        </div>
      )}
    </div>
  );
}
