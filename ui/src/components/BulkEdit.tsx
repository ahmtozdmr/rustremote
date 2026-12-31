import { useEffect, useId, useMemo, useState, type ReactNode } from "react";
import { api, errorText, type BulkChange, type BulkField, type BulkSummary, type Inh, type Protocol, type Settings, type Tree, type TreeNode } from "../api";
import { canRun } from "../bulkRun";
import { useLayer } from "../escape";
import { ESC } from "../escapeStack";
import { NodeIcon } from "../icons";
import { t, useLang } from "../i18n";
import { jumpChoices } from "../jump";
import { useNativeRdp } from "../platform";
import { folderChoices, hostsOf, tally } from "../selection";
import { DEFAULT_LINE, onNetwork, protocolTag } from "../serial";
import { draftTags, knownTags, type TagDraft } from "../tags";
import JumpInput from "./JumpInput";
import Movable from "./Movable";
import TagInput from "./TagInput";
import { DeviceKindInput } from "./DeviceKindInput";
import { ColorPicker, IconPicker, InheritSwitch, input, ManagementInput, PROTOCOLS, rdpModes, ResolutionInput, Select, SerialLineInput, SshAlgorithmsInput, SshAuthInput, Toggle } from "./nodeFields";

/** Names listed under "affected hosts". */
const LISTED = 300;

/** "root (210), admin (12), +3": what the hosts have now. */
function describe(values: (string | null)[]): string {
  const [first, second, third, ...rest] = tally(values.map((v) => v || t("bulk.none")));
  const shown = [first, second, third].flatMap((v) => (v ? [`${v.value} (${v.count})`] : []));
  return t("bulk.now", { values: shown.join(", ") + (rest.length > 0 ? `, +${rest.length}` : "") });
}

/** A value that is only changed when its box is ticked. */
function Line({ label, now, count, on, onToggle, side, children }: {
  label: string;
  now?: string;
  /** Hosts or rows it changes. */
  count?: string;
  on: boolean;
  onToggle: (on: boolean) => void;
  side?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className={`space-y-1.5 border-l-2 py-0.5 pl-2.5 ${on ? "border-sky-500" : "border-transparent"}`}>
      <div className="flex items-center gap-2">
        <label className="flex min-w-0 flex-1 items-center gap-2">
          <input type="checkbox" checked={on} onChange={(e) => onToggle(e.target.checked)} />
          <span className={on ? "" : "text-slate-400"}>{label}</span>
          {now && <span className="min-w-0 truncate text-xs text-slate-500" title={now}>{now}</span>}
        </label>
        {on && count && <span className="shrink-0 text-xs text-sky-400">{count}</span>}
        {on && side}
      </div>
      {on && children}
    </div>
  );
}

interface Props {
  tree: Tree;
  /** Selected rows; folders stand for the hosts in them. */
  ids: string[];
  /** Known panel names, offered as suggestions. */
  panels: string[];
  /** Every host, to choose a jump server from. */
  nodes: TreeNode[];
  onSaved: (tree: Tree, summary: BulkSummary) => void;
  onClose: () => void;
}

/** Change several hosts at once: only what is ticked, with the number of hosts shown before saving. */
export default function BulkEdit({ tree, nodes, ids, panels, onSaved, onClose }: Props) {
  useLang();
  useLayer(ESC.dialog, onClose);
  const nativeRdp = useNativeRdp();
  const panelList = useId();
  const byId = useMemo(() => new Map(tree.nodes.map((n) => [n.id, n])), [tree]);
  const hosts = useMemo(() => hostsOf(tree, ids), [tree, ids]);
  const folders = useMemo(() => folderChoices(tree, new Set(ids)), [tree, ids]);

  const [ticked, setTicked] = useState<ReadonlySet<BulkField>>(new Set());
  const [values, setValues] = useState<Partial<Settings>>({});
  const [icon, setIcon] = useState<{ name: string | null } | null>(null);
  const [port, setPort] = useState<string | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const [addTags, setAddTags] = useState<TagDraft | null>(null);
  const [removeTags, setRemoveTags] = useState<TagDraft | null>(null);
  const allTags = useMemo(() => knownTags(tree.nodes), [tree]);
  const hostTags = useMemo(() => knownTags(hosts), [hosts]);
  const [preview, setPreview] = useState<{ of: string; summary: BulkSummary } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // What the fields below are for: the protocols the hosts have after the change.
  const chosen = ticked.has("protocol") ? values.protocol : undefined;
  const protocols = new Set<Protocol>(chosen && chosen !== "inherit" ? [chosen.value] : hosts.map((h) => h.protocol));
  const has = (...list: Protocol[]) => list.some((p) => protocols.has(p));
  const shown: Record<BulkField, boolean> = {
    protocol: true,
    username: [...protocols].some(onNetwork),
    panel: true,
    color: true,
    domain: has("rdp"),
    ssh_auth: has("ssh", "sftp"),
    auto_open_sftp: has("ssh", "sftp"),
    sftp_access: has("ssh"),
    rdp_mode: has("rdp"),
    rdp_resolution: has("rdp"),
    rdp_no_nla: has("rdp"),
    rdp_no_sound: has("rdp"),
    rdp_no_clipboard: has("rdp"),
    vnc_view_only: has("vnc"),
    vnc_no_clipboard: has("vnc"),
    web_engine: has("web"),
    web_ignore_cert_errors: has("web"),
    web_auto_login: has("web"),
    management: has("ssh", "sftp"),
    device_kind: has("ssh", "sftp"),
    ssh_algorithms: has("ssh", "sftp"),
    serial_line: has("serial"),
    jump: [...protocols].some(onNetwork),
  };
  const fields = [...ticked].filter((f) => shown[f]);

  /** Ticked without a value: an empty box must not wipe what hundreds of hosts have. */
  const incomplete =
    fields.some((f) => {
      const v = values[f];
      if (!v || v === "inherit") return !v;
      if (f === "username" || f === "domain" || f === "panel" || f === "management" || f === "jump") return !String(v.value ?? "").trim();
      return f === "ssh_auth" && typeof v.value === "object" && !(v.value as { private_key: { path: string } }).private_key.path.trim();
    }) ||
    (port !== null && port !== "default" && !/^[1-9]\d{0,4}$/.test(port)) ||
    Number(port) > 65535 ||
    folder === "" ||
    [addTags, removeTags].some((draft) => draft && draftTags(draft).length === 0);

  const change: BulkChange | null = useMemo(() => {
    if (incomplete || (fields.length === 0 && !icon && port === null && folder === null && !addTags && !removeTags)) return null;
    return {
      fields,
      settings: Object.fromEntries(fields.map((f) => [f, values[f]])),
      icon,
      port: port === null ? null : { port: port === "default" ? null : Number(port) },
      move_to: folder === null ? null : { parent: folder === "root" ? null : folder, index: null },
      add_tags: addTags ? draftTags(addTags) : [],
      remove_tags: removeTags ? draftTags(removeTags) : [],
    };
    // `fields` follows from these two.
  }, [incomplete, fields.join(), values, icon, port, folder, addTags, removeTags]);
  const wanted = change ? JSON.stringify(change) : "";

  // Counted by the code that saves, so the numbers are the ones that will be true.
  useEffect(() => {
    if (!change) return;
    let dropped = false;
    const timer = window.setTimeout(() => {
      api
        .bulkPreview(ids, change)
        .then((summary) => {
          if (dropped) return;
          setPreview({ of: wanted, summary });
          setError(null);
        })
        .catch((err) => !dropped && setError(errorText(err)));
    }, 150);
    return () => {
      dropped = true;
      window.clearTimeout(timer);
    };
  }, [wanted, ids]);
  const summary = change && preview?.of === wanted ? preview.summary : null;
  const does = summary && [
    summary.changed.length > 0 && t("bulk.will_change", { n: summary.changed.length }),
    summary.moved > 0 && t("bulk.will_move", { n: summary.moved }),
  ].filter(Boolean).join(", ");

  async function save() {
    if (!change || !does || busy) return;
    setBusy(true);
    try {
      const saved = await api.bulkEdit(ids, change);
      onSaved(saved.tree, saved.summary);
      onClose();
    } catch (err) {
      setError(errorText(err));
      setBusy(false);
    }
  }

  const hostCount = (n: number | undefined) => (n === undefined ? undefined : t("bulk.hosts", { n }));

  function field<K extends BulkField>(
    key: K,
    label: string,
    start: Exclude<NonNullable<Settings[K]>, "inherit"> extends { value: infer V } ? V : never,
    control: (value: typeof start, set: (value: typeof start) => void) => ReactNode,
    now?: string,
  ) {
    if (!shown[key]) return null;
    const value = (values[key] ?? { value: start }) as Inh<typeof start>;
    const set = (next: Inh<typeof start>) => setValues((prev) => ({ ...prev, [key]: next }));
    return (
      <Line
        key={key}
        label={label}
        now={now}
        on={ticked.has(key)}
        count={hostCount(summary?.fields.find(([f]) => f === key)?.[1])}
        onToggle={(on) => {
          setTicked((prev) => new Set(on ? [...prev, key] : [...prev].filter((f) => f !== key)));
          set(value);
        }}
        side={<InheritSwitch label={label} inheriting={value === "inherit"} onChange={(inherit) => set(inherit ? "inherit" : { value: start })} />}
      >
        {value !== "inherit" && control(value.value, (v) => set({ value: v }))}
      </Line>
    );
  }
  const text = (list?: string) => (v: string | null, set: (v: string | null) => void) => (
    <input className={input} list={list} value={v ?? ""} placeholder={t("bulk.type_value")} onChange={(e) => set(e.target.value)} autoFocus />
  );
  const toggle = (label: string) => (v: boolean, set: (v: boolean) => void) => <Toggle value={v} onChange={set} text={label} />;
  /** The value all hosts have already, as a start. */
  const shared = (list: (string | null)[]) => (new Set(list).size === 1 ? (list[0] ?? null) : null);

  const now = {
    folder: describe(ids.map((id) => byId.get(byId.get(id)?.parent ?? "")?.name ?? t("app.root_option"))),
    protocol: describe(hosts.map((h) => protocolTag(h.protocol))),
    username: describe(hosts.map((h) => h.username)),
    panel: describe(hosts.map((h) => h.panel)),
    color: describe(hosts.map((h) => h.color && t(`color.${h.color}`))),
    port: describe(hosts.filter((h) => h.protocol !== "web" && onNetwork(h.protocol)).map((h) => String(h.port ?? ""))),
    tags: describe(hosts.flatMap((h) => (h.tags.length > 0 ? h.tags : [null]))),
    jump: describe(hosts.map((h) => h.jump ? (nodes.find((n) => n.id === h.jump)?.name ?? t("jump.gone")) : null)),
    icon: describe(hosts.map((h) => h.icon ?? t("editor.default"))),
  };

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/60">
      <Movable as="form"
        className="flex max-h-[88vh] w-[38rem] flex-col rounded-xl border border-slate-700 bg-slate-900 p-6 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <h2 className="text-base font-semibold">{t("bulk.title", { n: hosts.length })}</h2>
        <p className="mb-3 mt-1 text-xs text-slate-400">{t("bulk.intro")}</p>
        <div className="space-y-2.5 overflow-y-auto pr-1">
          <Line label={t("editor.folder")} now={now.folder} on={folder !== null} count={summary ? t("bulk.rows", { n: summary.moved }) : undefined} onToggle={(on) => setFolder(on ? "" : null)}>
            <select className={input} value={folder ?? ""} onChange={(e) => setFolder(e.target.value)}>
              <option value="" disabled>{t("bulk.choose_folder")}</option>
              <option value="root">{t("app.root_option")}</option>
              {folders.map((f) => (
                <option key={f.id} value={f.id}>{f.label}</option>
              ))}
            </select>
            <p className="text-xs text-slate-500">{t("bulk.folder_hint")}</p>
          </Line>
          {field("username", t("editor.username"), shared(hosts.map((h) => h.username)), text(), now.username)}
          {ticked.has("username") && !!summary?.ownPasswords && (
            <p className="pl-3 text-xs text-amber-400">{t("bulk.own_passwords", { n: summary.ownPasswords })}</p>
          )}
          {field("panel", t("editor.panel"), shared(hosts.map((h) => h.panel)), text(panelList), now.panel)}
          <datalist id={panelList}>
            {panels.map((p) => (
              <option key={p} value={p} />
            ))}
          </datalist>
          <Line label={t("tags.add")} now={now.tags} on={!!addTags} count={hostCount(summary?.tags)} onToggle={(on) => setAddTags(on ? { tags: [], text: "" } : null)}>
            {addTags && <TagInput value={addTags} onChange={setAddTags} known={allTags} autoFocus />}
          </Line>
          {hostTags.length > 0 && (
            <Line label={t("tags.take_off")} on={!!removeTags} count={hostCount(summary?.tags)} onToggle={(on) => setRemoveTags(on ? { tags: [], text: "" } : null)}>
              {removeTags && <TagInput value={removeTags} onChange={setRemoveTags} known={hostTags} autoFocus />}
              <p className="text-xs text-slate-500">{t("tags.take_off_hint")}</p>
            </Line>
          )}
          {field("color", t("color.label"), shared(hosts.map((h) => h.color)), (v, set) => <ColorPicker value={v} onChange={set} />, now.color)}
          <Line label={t("editor.icon")} now={now.icon} on={!!icon} count={hostCount(summary?.icons)} onToggle={(on) => setIcon(on ? { name: null } : null)}>
            <IconPicker value={icon?.name ?? null} onChange={(name) => setIcon({ name })} />
          </Line>
          {field("protocol", t("editor.protocol"), hosts[0]?.protocol ?? "ssh", (v, set) => <Select value={v} options={PROTOCOLS} onChange={set} />, now.protocol)}
          {[...protocols].some((p) => p !== "web" && onNetwork(p)) && (
            <Line label={t("editor.port")} now={now.port} on={port !== null} count={hostCount(summary?.ports)} onToggle={(on) => setPort(on ? "" : null)}>
              <div className="flex items-center gap-4">
                <input className={`${input} max-w-28`} inputMode="numeric" value={port === "default" ? "" : (port ?? "")} disabled={port === "default"} placeholder="22" onChange={(e) => setPort(e.target.value.trim())} />
                <Toggle value={port === "default"} onChange={(on) => setPort(on ? "default" : "")} text={t("bulk.default_port")} />
              </div>
            </Line>
          )}
          {field("jump", t("jump.label"), shared(hosts.map((h) => h.jump ?? null)), (v, set) => (
            <>
              <JumpInput value={v} nodes={nodes} choices={jumpChoices(nodes, null)} onChange={set} />
              <p className="text-xs text-slate-500">{t("jump.hint_bulk")}</p>
            </>
          ), now.jump)}
          {field("domain", t("editor.domain"), null, text())}
          {field("ssh_auth", t("editor.ssh_auth"), "password", (v, set) => <SshAuthInput value={v} onChange={set} />)}
          {field("sftp_access", "SFTP", "auto", (v, set) => <Select value={v} options={["auto", "on", "off"]} onChange={set} />)}
          {field("ssh_algorithms", t("editor.ssh_algorithms"), "allow_old", (v, set) => <SshAlgorithmsInput value={v} onChange={set} />)}
          {field("auto_open_sftp", t("editor.auto_sftp"), true, toggle(t("editor.auto_sftp_toggle")))}
          {field("management", t("management.menu"), "proxmox", (v, set) => <ManagementInput value={v} onChange={set} />)}
          {field("device_kind", t("kind.label"), null, (v, set) => <DeviceKindInput value={{ value: v ?? null }} onChange={(next) => set(next === "inherit" ? null : next.value)} />)}
          {field("serial_line", t("serial.line"), DEFAULT_LINE, (v, set) => <SerialLineInput value={v} onChange={set} />)}
          {field("rdp_mode", t("editor.rdp_mode"), "embedded", (v, set) => <Select value={v} options={rdpModes(nativeRdp, v)} onChange={set} />)}
          {field("rdp_resolution", t("editor.resolution"), "fit_to_window", (v, set) => <ResolutionInput value={v} onChange={set} />)}
          {field("rdp_no_nla", t("editor.rdp_security"), false, (v, set) => <Toggle value={!v} onChange={(on) => set(!on)} text={t("editor.nla")} />)}
          {field("rdp_no_sound", t("editor.rdp_sound"), false, (v, set) => <Toggle value={!v} onChange={(on) => set(!on)} text={t("editor.rdp_sound_toggle")} />)}
          {field("rdp_no_clipboard", t("editor.rdp_clipboard"), false, (v, set) => <Toggle value={!v} onChange={(on) => set(!on)} text={t("editor.rdp_clipboard_toggle")} />)}
          {field("vnc_view_only", t("editor.vnc"), true, toggle(t("editor.view_only")))}
          {field("vnc_no_clipboard", t("editor.vnc_clipboard"), false, (v, set) => <Toggle value={!v} onChange={(on) => set(!on)} text={t("editor.rdp_clipboard_toggle")} />)}
          {field("web_engine", t("editor.web_engine"), "embedded_web_view", (v, set) => <Select value={v} options={["embedded_web_view", "external_chrome"]} onChange={set} />)}
          {field("web_ignore_cert_errors", t("editor.certificate"), false, toggle(t("editor.ignore_cert")))}
          {field("web_auto_login", t("editor.auto_login"), true, toggle(t("editor.auto_login_toggle")))}
        </div>

        {summary && summary.changed.length > 0 && (
          <details className="mt-3 rounded-lg border border-slate-800 px-3 py-2 text-xs">
            <summary className="cursor-pointer text-slate-300">{t("bulk.affected", { n: summary.changed.length })}</summary>
            <ul className="mt-1.5 max-h-40 space-y-0.5 overflow-y-auto">
              {summary.changed.slice(0, LISTED).map((id) => {
                const host = byId.get(id);
                return (
                  host && (
                    <li key={id} className="flex items-center gap-1.5">
                      <NodeIcon icon={host.icon} protocol={host.protocol} isFolder={false} size={12} className="text-slate-400" />
                      <span className="truncate">{host.name}</span>
                      <span className="ml-auto shrink-0 font-mono text-slate-500">{host.host}</span>
                    </li>
                  )
                );
              })}
              {summary.changed.length > LISTED && <li className="text-slate-500">+{summary.changed.length - LISTED}</li>}
            </ul>
          </details>
        )}
        {error && <p className="mt-2 text-red-400">{error}</p>}
        <div className="mt-4 flex items-center justify-end gap-2">
          <p className="mr-auto text-xs text-slate-500">{incomplete ? t("bulk.incomplete") : !change ? t("bulk.tick") : does === "" ? t("bulk.nothing") : ""}</p>
          <button type="button" onClick={onClose} className="shrink-0 rounded-md px-3 py-1.5 hover:bg-slate-800">
            {t("common.cancel_btn")}
          </button>
          <button type="submit" disabled={!does || busy} className="shrink-0 rounded-md bg-sky-600 px-4 py-1.5 font-medium text-white hover:bg-sky-500 disabled:opacity-50">
            {does || t("common.save")}
          </button>
        </div>
      </Movable>
    </div>
  );
}

/** Under the tree while several rows are selected. */
export function SelectionPanel({ tree, ids, onEdit, onRun, onNetwork, onClear }: { tree: Tree; ids: string[]; /** Missing when hosts of a team list are among them. */ onEdit?: () => void; /** Missing in basic mode. */ onRun?: () => void; /** Missing when no switch or firewall is among them. */ onNetwork?: (anchor: HTMLElement) => void; onClear: () => void }) {
  const hosts = useMemo(() => hostsOf(tree, ids), [tree, ids]);
  const kinds = tally(hosts.map((h) => protocolTag(h.protocol)));
  return (
    <div className="space-y-2 p-3 text-xs">
      <p className="text-sm font-semibold">{t("bulk.selected", { n: ids.length })}</p>
      <p className="text-slate-400">
        {t("bulk.hosts", { n: hosts.length })}
        {kinds.length > 0 && `: ${kinds.map((k) => `${k.value} ${k.count}`).join(", ")}`}
      </p>
      <div className="flex flex-wrap gap-2">
        <button className="rounded-md bg-sky-600 px-3 py-1 font-medium text-white hover:bg-sky-500 disabled:opacity-40" title={onEdit ? "F2" : t("team.no_edit")} disabled={!onEdit} onClick={onEdit}>
          {t("bulk.edit")}
        </button>
        {onRun && <button className="rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800 disabled:opacity-40" disabled={!hosts.some(canRun)} onClick={onRun}>
          {t("run.menu")}
        </button>}
        {onNetwork && <button className="rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800" aria-haspopup="menu" onClick={(e) => onNetwork(e.currentTarget)}>
          {t("net.menu")} ▾
        </button>}
        <button className="rounded-md border border-slate-700 px-3 py-1 hover:bg-slate-800" title="Esc" onClick={onClear}>
          {t("bulk.clear")}
        </button>
      </div>
      <p className="text-slate-500">{t("bulk.select_hint")}</p>
    </div>
  );
}
