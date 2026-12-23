import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { api, errorText, isAppError, type AppError, type ProxmoxInventory, type ProxmoxLogins, type ProxmoxLoginChoice, type ProxmoxRow, type Tree } from "../api";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { changeCount, firstPicks, hostOf, PROXMOX_TABS, rowsOf, selectionOf, tabCount, tabOf, toggled, type Picks, type ProxmoxTab } from "../proxmox";
import { folderChoices } from "../selection";
import { input } from "./settingsForm";

interface Props {
  /** Address to start with; empty when not opened from a host. */
  address: string;
  tree: Tree;
  onImported: (tree: Tree) => void;
  onClose: () => void;
}

const MAX_ROWS = 300;
/** Value of the login list for typing another login. */
const TYPED = "typed";
const primary = "rounded-md bg-sky-700 px-3 py-1.5 text-white hover:bg-sky-600 disabled:opacity-50";
const plain = "rounded-md px-3 py-1.5 hover:bg-slate-800 disabled:opacity-50";
const cell = "w-full rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5";

/** Nodes, machines and containers of a Proxmox cluster next to the tree; the user picks what is taken over. */
export default function ProxmoxImport({ address: start, tree, onImported, onClose }: Props) {
  const [address, setAddress] = useState(start);
  const [known, setKnown] = useState<ProxmoxLogins | null>(null);
  const [choice, setChoice] = useState(TYPED);
  const [username, setUsername] = useState("");
  const [secret, setSecret] = useState("");
  const [save, setSave] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [certificate, setCertificate] = useState<AppError | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [inventory, setInventory] = useState<ProxmoxInventory | null>(null);
  const [picks, setPicks] = useState<Picks | null>(null);
  const [tab, setTab] = useState<ProxmoxTab>("new");
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState("");
  const [newFolder, setNewFolder] = useState("");
  const [tags, setTags] = useState(true);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<{ added: number; updated: number } | null>(null);
  const folders = useMemo(() => folderChoices(tree, new Set()), [tree]);
  const reading = useRef<AbortController | null>(null);
  useEffect(() => () => reading.current?.abort(), []);

  function close() {
    if (busy) return;
    if (reading.current) reading.current.abort();
    else onClose();
  }
  useLayer(ESC.dialog, close);

  // The newest answer wins when the address is changed quickly.
  const asked = useRef(0);
  async function lookUp(text: string) {
    const id = ++asked.current;
    if (!text.trim()) return setKnown(null);
    try {
      const next = await api.proxmoxLogins(text);
      if (id !== asked.current) return;
      setKnown(next);
      setChoice(next.logins.length ? "0" : TYPED);
      setError(null);
    } catch (err) {
      if (id === asked.current) setError(errorText(err));
    }
  }
  useEffect(() => void lookUp(start), [start]);

  function login(): ProxmoxLoginChoice {
    const found = choice === TYPED ? null : known?.logins[Number(choice)];
    if (!found) return { kind: "typed", username, secret, save: save && !!known?.protected };
    return found.id ? { kind: "device", id: found.id } : { kind: "host" };
  }

  async function read(trust: string | null) {
    const stop = new AbortController();
    reading.current = stop;
    setError(null);
    setCertificate(null);
    setProgress({ done: 0, total: 0 });
    try {
      const next = await api.proxmoxFetch({ address, login: login(), trust }, setProgress, stop.signal);
      setInventory(next);
      setPicks(firstPicks(next));
      setTab(PROXMOX_TABS.find((x) => tabCount(next, x)) ?? "new");
      setFolder(next.folder ?? "");
      setNewFolder(next.name);
      setSecret("");
    } catch (err) {
      if (isAppError(err) && (err.code === "certificate_unknown" || err.code === "certificate_changed")) setCertificate(err);
      else if (!stop.signal.aborted) setError(errorText(err));
    } finally {
      reading.current = null;
      setProgress(null);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!progress) void read(null);
  }

  const selection = inventory && picks && selectionOf(inventory, picks);
  const changes = selection ? changeCount(selection) : 0;

  async function run() {
    if (!inventory || !selection) return;
    setBusy(true);
    setError(null);
    try {
      const target = folder ? { folder } : { new: newFolder };
      const result = await api.proxmoxApply(inventory.id, { ...selection, target, guests: t("proxmox.guests_folder"), tags });
      onImported(result.tree);
      setDone(result);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  if (done) {
    return (
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
        <div role="dialog" aria-label={t("proxmox.title")} className="w-[30rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
          <h2 className="text-base font-semibold">{t("proxmox.title")}</h2>
          <p className="text-emerald-400">{t("proxmox.done", done)}</p>
          {done.added > 0 && <p className="text-xs text-slate-400">{t("proxmox.done_hint")}</p>}
          <div className="flex justify-end">
            <button type="button" autoFocus className={primary} onClick={onClose}>
              {t("common.ok")}
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (!inventory || !picks) {
    const typed = choice === TYPED;
    const changed = certificate?.code === "certificate_changed";
    return (
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
        <form role="dialog" aria-label={t("proxmox.title")} onSubmit={submit} className="w-[34rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
          <h2 className="text-base font-semibold">{t("proxmox.title")}</h2>
          <p className="text-xs text-slate-500">{t("proxmox.info")}</p>
          <fieldset disabled={!!progress} className="space-y-3">
            <label className="block space-y-1">
              <span className="text-xs text-slate-400">{t("proxmox.address")}</span>
              <input
                autoFocus={!start}
                autoComplete="off"
                spellCheck={false}
                className={input}
                placeholder="10.0.0.1"
                value={address}
                onChange={(e) => {
                  setAddress(e.target.value);
                  setCertificate(null);
                  // A stored login belongs to the address it was offered for.
                  setKnown(null);
                  setChoice(TYPED);
                }}
                onBlur={() => !known && void lookUp(address)}
              />
            </label>
            {known && known.logins.length > 0 && (
              <label className="block space-y-1">
                <span className="text-xs text-slate-400">{t("proxmox.login")}</span>
                <select className={input} value={choice} onChange={(e) => setChoice(e.target.value)}>
                  {known.logins.map((item, i) => (
                    <option key={item.id ?? "host"} value={i}>
                      {`${item.username} (${t(item.token ? "proxmox.login_token" : item.id ? "proxmox.login_device" : "proxmox.login_host")})`}
                    </option>
                  ))}
                  <option value={TYPED}>{t("proxmox.login_other")}</option>
                </select>
              </label>
            )}
            {typed && (
              <>
                <div className="flex gap-2">
                  <label className="block min-w-0 flex-1 space-y-1">
                    <span className="text-xs text-slate-400">{t("proxmox.username")}</span>
                    <input autoComplete="off" spellCheck={false} className={input} placeholder="monitor@pve!rustremote" value={username} onChange={(e) => setUsername(e.target.value)} />
                  </label>
                  <label className="block min-w-0 flex-1 space-y-1">
                    <span className="text-xs text-slate-400">{t("proxmox.secret")}</span>
                    <input type="password" autoComplete="off" className={input} value={secret} onChange={(e) => setSecret(e.target.value)} />
                  </label>
                </div>
                {known?.protected && (
                  <label className="flex items-center gap-2 text-xs">
                    <input type="checkbox" checked={save} onChange={(e) => setSave(e.target.checked)} />
                    {t("proxmox.save")}
                  </label>
                )}
                <p className="text-xs text-slate-500">{t("proxmox.token_hint")}</p>
              </>
            )}
          </fieldset>
          {certificate && (
            <div className={`space-y-2 rounded-md border p-3 text-xs ${changed ? "border-red-700 bg-red-950/40 text-red-200" : "border-amber-700 bg-amber-950/30 text-amber-200"}`}>
              <p>{t(changed ? "proxmox.cert_changed" : "proxmox.cert_new", { addr: `${certificate.host}:${certificate.port}` })}</p>
              <p className="select-text break-all font-mono">{certificate.fingerprint}</p>
              <button type="button" className={`rounded-md border px-3 py-1 ${changed ? "border-red-700 hover:bg-red-900/50" : "border-amber-700 hover:bg-amber-900/40"}`} onClick={() => void read(certificate.fingerprint ?? null)}>
                {t("proxmox.cert_trust")}
              </button>
            </div>
          )}
          {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
          {progress && <p className="text-xs text-slate-400">{t(progress.total ? "proxmox.reading_n" : "proxmox.reading", progress)}</p>}
          <div className="flex justify-end gap-2">
            <button type="button" className={plain} onClick={close}>
              {t("common.cancel")}
            </button>
            <button type="submit" disabled={!!progress || !address.trim() || (typed && (!username.trim() || !secret))} className={primary}>
              {t("proxmox.read")}
            </button>
          </div>
        </form>
      </div>
    );
  }

  const rows = rowsOf(inventory, tab, query);
  const canAdd = tab !== "gone" && tab !== "same" && tab !== "changed";
  const pickable = canAdd ? rows.filter((row) => hostOf(row, picks)) : [];
  const denied = inventory.rows.some((row) => row.noAddress === "denied");
  const setHost = (row: ProxmoxRow, host: string) =>
    // Typing an address picks the row, clearing it takes it out.
    setPicks({ ...picks, hosts: { ...picks.hosts, [row.key]: host }, add: tabOf(row) === "no_address" ? toggled(picks.add, [row.key], !!host.trim()) : picks.add });

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <div role="dialog" aria-label={t("proxmox.title")} className="flex max-h-[90vh] w-[56rem] max-w-[95vw] flex-col gap-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">
          {t("proxmox.title")}
          <span className="ml-2 text-xs font-normal text-slate-500">{inventory.name}</span>
        </h2>
        <div className="flex flex-wrap items-center gap-1">
          {PROXMOX_TABS.filter((x) => tabCount(inventory, x) > 0).map((x) => (
            <button
              key={x}
              type="button"
              className={`rounded-md px-2 py-1 text-xs ${tab === x ? "bg-sky-800 text-white" : `${x === "gone" || x === "changed" ? "text-amber-400" : "text-slate-400"} hover:bg-slate-800`}`}
              onClick={() => setTab(x)}
            >
              {t(`proxmox.tab.${x}`)} {tabCount(inventory, x)}
            </button>
          ))}
          {tab !== "gone" && <input className="ml-auto w-48 rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs" placeholder={t("proxmox.filter")} aria-label={t("proxmox.filter")} value={query} onChange={(e) => setQuery(e.target.value)} />}
        </div>
        <p className="text-xs text-slate-500">{t(`proxmox.tabinfo.${tab}`)}</p>
        {tab === "no_address" && denied && <p className="text-xs text-amber-400">{t("proxmox.denied_hint")}</p>}
        <div className="min-h-32 flex-1 overflow-y-auto rounded-md border border-slate-800">
          <table className="w-full table-fixed text-left text-xs">
            {pickable.length > 0 && (
              <thead className="sticky top-0 bg-slate-900 text-slate-400">
                <tr className="border-b border-slate-800">
                  <th className="w-9 py-1.5 pl-3">
                    <input
                      type="checkbox"
                      aria-label={t("proxmox.all")}
                      checked={pickable.every((row) => picks.add.has(row.key))}
                      onChange={(e) => setPicks({ ...picks, add: toggled(picks.add, pickable.map((row) => row.key), e.target.checked) })}
                    />
                  </th>
                  <th colSpan={4} className="font-normal">
                    {t("proxmox.all")}
                  </th>
                </tr>
              </thead>
            )}
            <tbody>
              {tab === "gone" &&
                inventory.gone.slice(0, MAX_ROWS).map((item) => (
                  <tr key={item.id} className="border-b border-slate-800 last:border-0">
                    <td className="truncate px-3 py-1.5">{item.path}</td>
                  </tr>
                ))}
              {rows.slice(0, MAX_ROWS).map((row) => (
                <tr key={row.key} data-key={row.key} className="border-b border-slate-800 last:border-0">
                  <td className="w-9 py-1.5 pl-3">
                    {canAdd && (
                      <input
                        type="checkbox"
                        aria-label={row.name}
                        disabled={!hostOf(row, picks)}
                        checked={picks.add.has(row.key) && !!hostOf(row, picks)}
                        onChange={(e) => setPicks({ ...picks, add: toggled(picks.add, [row.key], e.target.checked) })}
                      />
                    )}
                  </td>
                  <td className="truncate py-1.5 pr-2" title={row.name}>
                    {row.name}
                    {!row.running && <span className="ml-1.5 text-slate-500">({t(row.kind === "node" ? "proxmox.offline" : "proxmox.stopped")})</span>}
                  </td>
                  <td className="w-40 truncate py-1.5 pr-2 text-slate-400" title={row.tags.join(", ")}>
                    {row.kind === "node" ? t("proxmox.node") : `${row.kind === "vm" ? "VM" : "CT"} ${row.vmid} · ${row.node}`}
                  </td>
                  <td className="w-56 py-1 pr-2">
                    {!canAdd ? (
                      <span className="text-slate-400">{row.addresses[0]}</span>
                    ) : row.addresses.length > 1 ? (
                      <select className={cell} aria-label={t("proxmox.host_of", { name: row.name })} value={hostOf(row, picks)} onChange={(e) => setHost(row, e.target.value)}>
                        {row.addresses.map((host) => (
                          <option key={host}>{host}</option>
                        ))}
                      </select>
                    ) : row.addresses.length === 1 ? (
                      <span className="px-1.5">{row.addresses[0]}</span>
                    ) : (
                      <input className={cell} aria-label={t("proxmox.host_of", { name: row.name })} placeholder={t("proxmox.type_address")} value={picks.hosts[row.key] ?? ""} onChange={(e) => setHost(row, e.target.value)} />
                    )}
                  </td>
                  <td className="w-64 truncate py-1.5 pr-3 text-slate-400" title={row.path ?? undefined}>
                    {row.status === "changed" ? (
                      <span className="flex flex-col gap-1">
                        {(["rename", "readdress"] as const).map((field) => {
                          const update = row[field];
                          return (
                            update && (
                              <label key={field} className="flex items-center gap-1.5 text-amber-200">
                                <input type="checkbox" checked={picks[field].has(row.key)} onChange={(e) => setPicks({ ...picks, [field]: toggled(picks[field], [row.key], e.target.checked) })} />
                                <span className="truncate" title={`${update.from} → ${update.to}`}>
                                  {t(`proxmox.${field}`)}: {update.from} → {update.to}
                                </span>
                              </label>
                            )
                          );
                        })}
                      </span>
                    ) : (
                      (row.path ?? (row.noAddress && t(`proxmox.no_address.${row.noAddress}`)))
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {rows.length > MAX_ROWS && <p className="text-xs text-slate-500">{t("proxmox.first_rows", { n: MAX_ROWS, total: rows.length })}</p>}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs">
          <label className="flex items-center gap-2">
            <span className="shrink-0 text-slate-400">{t("proxmox.folder")}</span>
            <select className={`${cell} max-w-56 py-1`} value={folder} onChange={(e) => setFolder(e.target.value)}>
              <option value="">{t("proxmox.new_folder")}</option>
              {folders.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
            {!folder && <input className={`${cell} max-w-44 py-1`} aria-label={t("proxmox.new_folder")} value={newFolder} onChange={(e) => setNewFolder(e.target.value)} />}
          </label>
          <label className="flex items-center gap-2">
            <input type="checkbox" checked={tags} onChange={(e) => setTags(e.target.checked)} />
            {t("proxmox.tags")}
          </label>
          {inventory.templates > 0 && <span className="text-slate-500">{t("proxmox.templates", { n: inventory.templates })}</span>}
        </div>
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" disabled={busy} className={plain} onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="button" disabled={busy || changes === 0 || (!!selection?.add.length && !folder && !newFolder.trim())} className={primary} onClick={() => void run()}>
            {t(busy ? "import.busy" : "proxmox.apply", { n: changes })}
          </button>
        </div>
      </div>
    </div>
  );
}
