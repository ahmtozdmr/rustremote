import { useMemo, useState } from "react";
import { api, errorText, type VirtualInventory, type VirtualRow, type VirtualSource, type Tree } from "../api";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { t } from "../i18n";
import { changeCount, CHOICES, firstPicks, hostOf, keptPicks, newNameOf, protocolOf, rowsOf, selectionOf, sourceAt, SOURCES, tabCount, tabOf, toggled, VIRTUAL_TABS, type Picks, type VirtualTab } from "../virtualImport";
import { folderChoices } from "../selection";
import Movable from "./Movable";
import VirtualClusters from "./VirtualClusters";
import VirtualServer, { plain, primary } from "./VirtualServer";

interface Props {
  /** System to start with. */
  source: VirtualSource;
  /** Address to start with; empty when not opened from a host. */
  address: string;
  tree: Tree;
  onImported: (tree: Tree) => void;
  onClose: () => void;
}

const MAX_ROWS = 300;
const cell = "w-full rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5";

/** Servers, machines and containers of Proxmox, VMware or Nutanix next to the tree; the user picks what is taken over. */
export default function VirtualImport({ source: first, address, tree, onImported, onClose }: Props) {
  const [source, setSource] = useState(first);
  const [inventory, setInventory] = useState<VirtualInventory | null>(null);
  const [picks, setPicks] = useState<Picks | null>(null);
  const [tab, setTab] = useState<VirtualTab>("new");
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState("");
  const [newFolder, setNewFolder] = useState("");
  const [tags, setTags] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<{ added: number; updated: number } | null>(null);
  const folders = useMemo(() => folderChoices(tree, new Set()), [tree]);
  // The first page closes itself: Esc there stops a running read first.
  useEscape(ESC.dialog, () => (busy ? undefined : onClose()), !!inventory);

  function show(next: VirtualInventory) {
    setInventory(next);
    setPicks(firstPicks(next));
    setTab(VIRTUAL_TABS.find((x) => tabCount(next, x)) ?? "new");
    setFolder(next.folder ?? "");
    setNewFolder(next.name);
  }

  /** One cluster was read again; the rest of the window stays as it is. */
  function refresh(next: VirtualInventory) {
    if (!inventory || !picks) return;
    setPicks(keptPicks(inventory, next, picks));
    setInventory(next);
    setTab(VIRTUAL_TABS.find((x) => x === tab && tabCount(next, x)) ?? VIRTUAL_TABS.find((x) => tabCount(next, x)) ?? "new");
  }

  const selection = inventory && picks && selectionOf(inventory, picks);
  const changes = selection ? changeCount(selection) : 0;

  async function run() {
    if (!inventory || !selection) return;
    setBusy(true);
    setError(null);
    try {
      const target = folder ? { folder } : { new: newFolder };
      const result = await api.virtualApply(inventory.id, { ...selection, target, guests: t("virtual.guests_folder"), tags });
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
        <Movable role="dialog" aria-label={t("virtual.title")} className="w-[30rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
          <h2 className="text-base font-semibold">{t("virtual.title")}</h2>
          <p className="text-emerald-400">{t("virtual.done", done)}</p>
          {done.added > 0 && <p className="text-xs text-slate-400">{t("virtual.done_hint")}</p>}
          <div className="flex justify-end">
            <button type="button" autoFocus className={primary} onClick={onClose}>
              {t("common.ok")}
            </button>
          </div>
        </Movable>
      </div>
    );
  }

  if (!inventory || !picks) {
    // Without an address it is the button.
    const chosen = sourceAt(source, "");
    return (
      <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
        <Movable role="dialog" aria-label={t("virtual.title")} className="w-[36rem] max-w-[95vw] space-y-3 rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
          <h2 className="text-base font-semibold">{t("virtual.title")}</h2>
          <p className="text-xs text-slate-500">{t("virtual.info")}</p>
          <VirtualServer source={source} address={address} fetch={api.virtualFetch} onRead={(next, from) => {
              setSource(from);
              show(next);
            }} onClose={onClose}>
            <div role="radiogroup" aria-label={t("virtual.source")} className="flex flex-wrap gap-1">
              {CHOICES.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  role="radio"
                  aria-checked={chosen === item.id}
                  className={`rounded-md px-3 py-1 ${chosen === item.id ? "bg-sky-800 text-white" : "text-slate-400 hover:bg-slate-800"}`}
                  onClick={() => setSource(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </VirtualServer>
        </Movable>
      </div>
    );
  }

  const whatIs = (row: VirtualRow) => {
    if (row.kind === "node") return source === "nutanix" ? `${t("virtual.node.nutanix")} · ${row.node}` : row.cluster ? `Node · ${row.cluster}` : t(`virtual.node.${source}`);
    const kind = { vm: "VM", container: "CT", controller: "CVM" }[row.kind];
    return [row.vmid === null ? kind : `${kind} ${row.vmid}`, row.node, row.cluster].filter(Boolean).join(" · ");
  };
  const rows = rowsOf(inventory, tab, query);
  const canAdd = tab !== "gone" && tab !== "same" && tab !== "changed";
  const pickable = canAdd ? rows.filter((row) => hostOf(row, picks)) : [];
  const denied = inventory.rows.some((row) => row.noAddress === "denied");
  const setHost = (row: VirtualRow, host: string) =>
    // Typing an address picks the row, clearing it takes it out.
    setPicks({ ...picks, hosts: { ...picks.hosts, [row.key]: host }, add: tabOf(row) === "no_address" ? toggled(picks.add, [row.key], !!host.trim()) : picks.add });

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/60">
      <Movable role="dialog" aria-label={t("virtual.title")} className="flex max-h-[90vh] w-[56rem] max-w-[95vw] flex-col gap-3 overflow-y-auto rounded-xl border border-slate-700 bg-slate-900 p-5 text-sm">
        <h2 className="text-base font-semibold">
          {t("virtual.title")}
          <span className="ml-2 text-xs font-normal text-slate-500">{`${SOURCES.find((item) => item.id === source)?.label} · ${inventory.name}`}</span>
        </h2>
        {inventory.clusters.length > 0 && <VirtualClusters inventory={inventory} onRead={refresh} />}
        <div className="flex flex-wrap items-center gap-1">
          {VIRTUAL_TABS.filter((x) => tabCount(inventory, x) > 0).map((x) => (
            <button
              key={x}
              type="button"
              className={`rounded-md px-2 py-1 text-xs ${tab === x ? "bg-sky-800 text-white" : `${x === "gone" || x === "changed" ? "text-amber-400" : "text-slate-400"} hover:bg-slate-800`}`}
              onClick={() => setTab(x)}
            >
              {t(`virtual.tab.${x}`)} {tabCount(inventory, x)}
            </button>
          ))}
          {tab !== "gone" && <input className="ml-auto w-48 rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs" placeholder={t("virtual.filter")} aria-label={t("virtual.filter")} value={query} onChange={(e) => setQuery(e.target.value)} />}
        </div>
        <p className="text-xs text-slate-500">{t(`virtual.tabinfo.${tab}`)}</p>
        {tab === "no_address" && denied && <p className="text-xs text-amber-400">{t("virtual.denied_hint")}</p>}
        <div className="min-h-32 flex-1 overflow-y-auto rounded-md border border-slate-800">
          <table className="w-full table-fixed text-left text-xs">
            {tab !== "gone" && (
              <colgroup>
                <col className="w-9" />
                <col />
                <col className="w-40" />
                {canAdd && <col className="w-20" />}
                <col className="w-48" />
                <col className="w-52" />
              </colgroup>
            )}
            {pickable.length > 0 && (
              <thead className="sticky top-0 bg-slate-900 text-slate-400">
                <tr className="border-b border-slate-800">
                  <th className="w-9 py-1.5 pl-3">
                    <input
                      type="checkbox"
                      aria-label={t("virtual.all")}
                      checked={pickable.every((row) => picks.add.has(row.key))}
                      onChange={(e) => setPicks({ ...picks, add: toggled(picks.add, pickable.map((row) => row.key), e.target.checked) })}
                    />
                  </th>
                  <th colSpan={5} className="font-normal">
                    {t("virtual.all")}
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
                  <td className={`truncate pr-2 ${canAdd ? "py-1" : "py-1.5"}`} title={row.name}>
                    {canAdd ? (
                      <input className={cell} aria-label={t("virtual.name_of", { name: row.name })} spellCheck={false} placeholder={row.name} value={picks.names[row.key] ?? row.name} onChange={(e) => setPicks({ ...picks, names: { ...picks.names, [row.key]: e.target.value } })} />
                    ) : (
                      row.name
                    )}
                    {(!row.running || newNameOf(row, picks)) && (
                      <span className={`text-slate-500 ${canAdd ? "block truncate pl-1.5" : "ml-1.5"}`}>
                        {!row.running && `(${t(row.kind === "node" ? "virtual.offline" : "virtual.stopped")}) `}
                        {newNameOf(row, picks) && t("virtual.was_named", { name: row.name })}
                      </span>
                    )}
                  </td>
                  <td className="w-40 truncate py-1.5 pr-2 text-slate-400" title={[whatIs(row), ...row.tags].join(", ")}>
                    {whatIs(row)}
                  </td>
                  {canAdd && (
                    <td className="w-20 py-1 pr-2">
                      {row.kind === "node" || row.kind === "controller" ? (
                        <span className="px-1.5 text-slate-400">SSH</span>
                      ) : (
                        <select className={cell} aria-label={t("virtual.protocol_of", { name: row.name })} value={protocolOf(row, picks)} onChange={(e) => setPicks({ ...picks, protocols: { ...picks.protocols, [row.key]: e.target.value === "rdp" ? "rdp" : "ssh" } })}>
                          <option value="ssh">SSH</option>
                          <option value="rdp">RDP</option>
                        </select>
                      )}
                    </td>
                  )}
                  <td className="w-48 py-1 pr-2">
                    {!canAdd ? (
                      <span className="text-slate-400">{row.addresses[0]}</span>
                    ) : row.addresses.length > 1 ? (
                      <select className={cell} aria-label={t("virtual.host_of", { name: row.name })} value={hostOf(row, picks)} onChange={(e) => setHost(row, e.target.value)}>
                        {row.addresses.map((host) => (
                          <option key={host}>{host}</option>
                        ))}
                      </select>
                    ) : row.addresses.length === 1 ? (
                      <span className="px-1.5">{row.addresses[0]}</span>
                    ) : (
                      <input className={cell} aria-label={t("virtual.host_of", { name: row.name })} placeholder={t("virtual.type_address")} value={picks.hosts[row.key] ?? ""} onChange={(e) => setHost(row, e.target.value)} />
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
                                  {t(`virtual.${field}`)}: {update.from} → {update.to}
                                </span>
                              </label>
                            )
                          );
                        })}
                      </span>
                    ) : (
                      (row.path ?? (row.noAddress && t(row.noAddress === "no_agent" && source === "vmware" ? "virtual.no_address.no_tools" : `virtual.no_address.${row.noAddress}`)))
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {rows.length > MAX_ROWS && <p className="text-xs text-slate-500">{t("virtual.first_rows", { n: MAX_ROWS, total: rows.length })}</p>}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs">
          <label className="flex items-center gap-2">
            <span className="shrink-0 text-slate-400">{t("virtual.folder")}</span>
            <select className={`${cell} max-w-56 py-1`} value={folder} onChange={(e) => setFolder(e.target.value)}>
              <option value="">{t("virtual.new_folder")}</option>
              {folders.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
            {!folder && <input className={`${cell} max-w-44 py-1`} aria-label={t("virtual.new_folder")} value={newFolder} onChange={(e) => setNewFolder(e.target.value)} />}
          </label>
          {inventory.rows.some((row) => row.tags.length > 0) && (
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={tags} onChange={(e) => setTags(e.target.checked)} />
              {t("virtual.tags")}
            </label>
          )}
          {inventory.templates > 0 && <span className="text-slate-500">{t("virtual.templates", { n: inventory.templates })}</span>}
        </div>
        {error && <p className="whitespace-pre-line text-xs text-red-400">{error}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" disabled={busy} className={plain} onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="button" disabled={busy || changes === 0 || (!!selection?.add.length && !folder && !newFolder.trim())} className={primary} onClick={() => void run()}>
            {t(busy ? "import.busy" : "virtual.apply", { n: changes })}
          </button>
        </div>
      </Movable>
    </div>
  );
}
