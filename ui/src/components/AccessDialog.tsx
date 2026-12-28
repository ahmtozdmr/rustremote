import { useEffect, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { bitOf, commonAccount, commonBits, masks, octal, parseOctal, toggle, type Bits } from "../access";
import { api, errorCode, errorText, type AccessChange, type AccessInfo } from "../api";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import type { FileEntry } from "../fileList";
import { t } from "../i18n";
import { useAdvanced } from "../useAdvanced";
import Movable from "./Movable";

interface Props {
  sessionId: string;
  entries: FileEntry[];
  onClose: () => void;
  /** Something was changed on the server. */
  onChanged: () => void;
}

const WHO = [
  ["access.owner", 6],
  ["access.group", 3],
  ["access.others", 0],
] as const;
const RIGHTS = [
  ["access.read", 4],
  ["access.write", 2],
  ["access.execute", 1],
] as const;
const SPECIAL_BITS = [
  ["setuid", 0o4000],
  ["setgid", 0o2000],
  ["sticky", 0o1000],
] as const;

/** A box that can also say "not the same for all files". */
function BitBox({ bits, bit, label, disabled, onChange }: { bits: Bits; bit: number; label: string; disabled?: boolean; onChange: (bits: Bits) => void }) {
  const state = bitOf(bits, bit);
  return (
    <input
      type="checkbox"
      className="size-4 accent-sky-500 disabled:opacity-40"
      aria-label={label}
      disabled={disabled}
      ref={(el) => {
        if (el) el.indeterminate = state === null;
      }}
      checked={state === true}
      onChange={() => onChange(toggle(bits, bit))}
    />
  );
}

/** Permissions and owner of files and folders on the server. */
export default function AccessDialog({ sessionId, entries, onClose, onChanged }: Props) {
  const advanced = useAdvanced();
  const [info, setInfo] = useState<AccessInfo | null>(null);
  const [before, setBefore] = useState<Bits>({ on: 0, mixed: 0 });
  const [bits, setBits] = useState<Bits>({ on: 0, mixed: 0 });
  const [typed, setTyped] = useState<string | null>(null);
  const [owner, setOwner] = useState("");
  const [group, setGroup] = useState("");
  /** Which of the two parts is applied; ticked by itself when something in it changes. */
  const [parts, setParts] = useState({ mode: false, owner: false });
  const [recursive, setRecursive] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** `offer`: the login may not do it. `ask`: sudo wants a password. */
  const [sudo, setSudo] = useState<"offer" | "ask" | null>(null);
  const [password, setPassword] = useState("");
  const stop = useRef<AbortController | null>(null);
  /** Where links lead to, once the server has said so: that is what gets changed. */
  const paths = (info?.entries ?? entries).map((e) => e.path);
  const folders = info?.entries.some((e) => e.is_dir) ?? false;

  function show(next: AccessInfo) {
    const now = commonBits(next.entries);
    setInfo(next);
    setBefore(now);
    setBits(now);
    setTyped(null);
    setOwner(commonAccount(next.entries.map((e) => e.uid), next.users));
    setGroup(commonAccount(next.entries.map((e) => e.gid), next.groups));
  }

  useEffect(() => {
    let live = true;
    api.sftpAccess(sessionId, paths).then((next) => live && show(next)).catch((err) => live && setError(errorText(err)));
    return () => {
      live = false;
      stop.current?.abort();
    };
    // The files are fixed while the window is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const close = () => {
    if (busy) stop.current?.abort();
    else onClose();
  };
  useEscape(ESC.dialog, close);

  function setMode(next: Bits) {
    setBits(next);
    setTyped(null);
    setParts((now) => ({ ...now, mode: true }));
  }

  const badOctal = typed !== null && parseOctal(typed, bits) === null;
  const ready = info !== null && !busy && !badOctal && ((parts.mode && !(info.entries.some((e) => e.mode === null))) || (parts.owner && (owner.trim() !== "" || group.trim() !== "")));

  async function apply(withSudo: boolean) {
    if (!info || busy) return;
    const change: AccessChange = {
      ...(parts.mode ? masks(before, bits, recursive) : { set: 0, clear: 0 }),
      owner: (parts.owner && owner.trim()) || null,
      group: (parts.owner && group.trim()) || null,
      recursive,
    };
    if (recursive && !withSudo) {
      const name = paths.length === 1 ? paths[0]! : t("sftp.selected", { n: entries.length });
      if (!(await ask(t("access.recursive_confirm", { name }), { title: "RustRemote", kind: "warning", okLabel: t("access.apply"), cancelLabel: t("common.cancel") }))) return;
    }
    setError(null);
    setBusy(t("access.applying"));
    try {
      if (withSudo) {
        await api.sftpSudoSetAccess(sessionId, paths, change, sudo === "ask" ? password : null);
      } else {
        stop.current = new AbortController();
        const result = await api.sftpSetAccess(sessionId, paths, change, (p) => setBusy(t("access.progress", { n: p.transferred, total: p.total ?? 0 })), stop.current.signal);
        if (result.failed > 0) {
          setError(t("access.failed", { done: result.done, failed: result.failed, name: result.first ?? "", reason: result.denied ? t("access.denied") : (result.reason ?? "") }));
          if (result.denied) setSudo("offer");
          onChanged();
          return;
        }
      }
      onChanged();
      onClose();
    } catch (err) {
      const code = errorCode(err);
      if (code === "sudo_password_needed" || code === "sudo_wrong_password") {
        setSudo("ask");
        setPassword("");
        setError(code === "sudo_wrong_password" ? t("access.sudo_wrong") : null);
      } else if (code === "sudo_failed") {
        setError(`${t("access.sudo_failed")}\n${(err as { message: string }).message}`);
        onChanged();
      } else if (code === "cancelled") {
        setError(t("access.stopped"));
        onChanged();
      } else setError(errorText(err));
    } finally {
      stop.current = null;
      setBusy(null);
    }
  }

  const input = "min-w-0 rounded-md border border-slate-700 bg-slate-950 px-2 py-1 outline-none focus:border-sky-500 disabled:opacity-40";
  const button = "rounded-md border border-slate-700 px-3 py-1.5 hover:bg-slate-800 disabled:opacity-40";
  const special = advanced || (before.on & 0o7000) !== 0;
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/50" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <Movable
        as="form"
        role="dialog"
        aria-label={t("access.title")}
        className="flex max-h-[90vh] w-[27rem] max-w-[95vw] flex-col gap-3 overflow-y-auto rounded-lg border border-slate-700 bg-slate-900 p-4 text-sm shadow-xl"
        onSubmit={(e) => {
          e.preventDefault();
          if (sudo) void apply(true);
          else if (ready) void apply(false);
        }}
      >
        <h2 className="font-semibold">{t("access.title")}</h2>
        <p className="select-text break-all font-mono text-xs text-slate-400">{paths.length === 1 ? paths[0]! : t("sftp.selected", { n: entries.length })}</p>
        {!info && !error && <p role="status" className="text-xs text-slate-400">{t("sftp.preparing")}</p>}
        {info && (
          <fieldset disabled={busy !== null || sudo !== null} className="flex min-w-0 flex-col gap-3">
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" className="accent-sky-500" checked={parts.mode} onChange={(e) => setParts({ ...parts, mode: e.target.checked })} />
              {t("access.permissions")}
            </label>
            <div className={`grid grid-cols-[1fr_repeat(3,5rem)] items-center gap-y-1.5 pl-6 ${parts.mode ? "" : "opacity-60"}`}>
              <span />
              {RIGHTS.map(([name]) => (
                <span key={name} className="text-center text-xs text-slate-400">{t(name)}</span>
              ))}
              {WHO.map(([who, shift]) => [
                <span key={who}>{t(who)}</span>,
                ...RIGHTS.map(([name, bit]) => (
                  <span key={name} className="flex justify-center">
                    <BitBox bits={bits} bit={bit << shift} label={`${t(who)}: ${t(name)}`} onChange={setMode} />
                  </span>
                )),
              ])}
              <span>{t("access.octal")}</span>
              <input
                className={`${input} col-span-1 font-mono ${badOctal ? "border-red-500" : ""}`}
                aria-label={t("access.octal")}
                maxLength={4}
                spellCheck={false}
                value={typed ?? octal(bits)}
                onChange={(e) => {
                  const next = parseOctal(e.target.value, bits);
                  if (next) setBits(next);
                  setTyped(e.target.value);
                  setParts((now) => ({ ...now, mode: true }));
                }}
              />
            </div>
            {special && !recursive && (
              <div className="flex gap-4 pl-6 text-xs">
                {SPECIAL_BITS.map(([name, bit]) => (
                  <label key={name} className="flex items-center gap-1.5">
                    <BitBox bits={bits} bit={bit} label={name} onChange={setMode} />
                    {name}
                  </label>
                ))}
              </div>
            )}
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" className="accent-sky-500" checked={parts.owner} onChange={(e) => setParts({ ...parts, owner: e.target.checked })} />
              {t("access.ownership")}
            </label>
            <div className={`grid grid-cols-[6rem_1fr] items-center gap-2 pl-6 ${parts.owner ? "" : "opacity-60"}`}>
              {([
                ["access.owner", owner, setOwner, info.users, "access-users"],
                ["access.group", group, setGroup, info.groups, "access-groups"],
              ] as const).map(([name, value, change, list, id]) => [
                <label key={name} htmlFor={`${id}-input`}>{t(name)}</label>,
                <span key={id} className="min-w-0">
                  <input
                    id={`${id}-input`}
                    className={`${input} w-full`}
                    list={id}
                    spellCheck={false}
                    autoComplete="off"
                    placeholder={entries.length > 1 ? t("access.unchanged") : ""}
                    value={value}
                    onChange={(e) => {
                      change(e.target.value);
                      setParts((now) => ({ ...now, owner: true }));
                    }}
                  />
                  <datalist id={id}>
                    {list.map((account) => (
                      <option key={account.name} value={account.name} />
                    ))}
                  </datalist>
                </span>,
              ])}
            </div>
            {folders && (
              <label className="flex items-start gap-2 border-t border-slate-800 pt-3">
                <input type="checkbox" className="mt-1 accent-sky-500" checked={recursive} onChange={(e) => setRecursive(e.target.checked)} />
                <span>
                  {t("access.recursive")}
                  <span className="block text-xs text-slate-500">{t("access.recursive_hint")}</span>
                </span>
              </label>
            )}
          </fieldset>
        )}
        {error && <p role="alert" className="select-text whitespace-pre-wrap break-words text-xs text-red-400">{error}</p>}
        {sudo === "offer" && <p className="text-xs text-slate-400">{t("access.sudo_offer")}</p>}
        {sudo === "ask" && (
          <label className="flex flex-col gap-1">
            {t("fileedit.sudo_password")}
            <input type="password" autoFocus autoComplete="off" className={input} value={password} onChange={(e) => setPassword(e.target.value)} />
          </label>
        )}
        <div className="flex items-center justify-end gap-2">
          {busy && <span role="status" className="mr-auto text-xs tabular-nums text-slate-400">{busy}</span>}
          <button type="button" className={button} onClick={close}>{t("common.cancel")}</button>
          {sudo ? (
            <button type="submit" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40" disabled={busy !== null || (sudo === "ask" && !password)}>
              {t("access.apply_sudo")}
            </button>
          ) : (
            <button type="submit" className="rounded-md bg-sky-600 px-3 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-40" disabled={!ready}>
              {t("access.apply")}
            </button>
          )}
        </div>
      </Movable>
    </div>
  );
}
