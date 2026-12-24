import { useEffect, useId, useMemo, useRef, useState } from "react";
import { open as openFile, save as saveFile } from "@tauri-apps/plugin-dialog";
import { api, confirmDelete, errorText, type CommandLibrary, type SavedCommand } from "../api";
import {
  commandParams,
  commandSections,
  defaultWords,
  DEVICE_KINDS,
  type DeviceKind,
  fillCommand,
  groupFits,
  hasShellCharacters,
  missingParams,
  newFromFile,
  parseCommandList,
  riskyPart,
  startValue,
  type CommandHost,
  type CommandValues,
} from "../commands";
import { packCommands, PACKS, sameCommands, type SameTopic } from "../commandPacks";
import { useEscape } from "../escape";
import { ESC } from "../escapeStack";
import { exportName } from "../fileName";
import { kindSpeaks } from "../deviceKind";
import { t } from "../i18n";
import { CATEGORIES, packIsOn, packShown, type PackChoices } from "../packs";
import CopyButton from "./CopyButton";
import PackSwitches from "./PackSwitches";
import type { SendResult } from "./TerminalView";

/** Terminal the commands go to. */
export interface CommandTarget {
  /** Tab of the terminal. */
  key: string;
  title: string;
  host: CommandHost;
  /** Name, folders, address and SSH server name: finds the matching groups. */
  text: string;
  /** Kind of the device, where it is known. */
  kind: string | null;
}

/** Whether ready-made commands of a kind are for this host: its own kind counts before its names. */
const packFits = (pack: DeviceKind | undefined, target: CommandTarget | null) => !!pack && (kindSpeaks(target?.kind, pack) ?? groupFits(pack.words, target?.text ?? ""));

interface Props {
  library: CommandLibrary;
  onLibrary: (library: CommandLibrary) => void;
  /** Null while no connected terminal is in front. */
  target: CommandTarget | null;
  onSend: (text: string, run: boolean) => SendResult | Promise<SendResult>;
  /** Run it on several hosts; secrets are not passed on. */
  onMany?: (command: { text: string; values: CommandValues; risky: boolean }) => void;
  /** Command chosen in the palette; a new object opens it again. */
  pick?: { id: string } | null;
  /** Ready-made packs that are switched on or off. */
  packChoices: PackChoices;
  onPackChoices: (next: PackChoices) => void;
  onClose?: () => void;
}

const field = "w-full rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs outline-none focus:border-sky-500";
const action = "shrink-0 rounded px-1.5 py-0.5 text-xs text-slate-400 hover:bg-slate-700 hover:text-slate-200";
const plain = "rounded-md border border-slate-700 px-2 py-1 text-xs hover:bg-slate-800 disabled:pointer-events-none disabled:opacity-40";
const primary = "rounded-md bg-sky-600 px-2 py-1 text-xs font-medium text-white hover:bg-sky-500 disabled:pointer-events-none disabled:opacity-40";

/** Typed values by command, kept while the app runs. Secrets are never put in. */
const remembered = new Map<string, CommandValues>();

/** When the vault is locked. */
export function forgetCommandValues() {
  remembered.clear();
}

/** The second click of a double click: the habit from the tree must not send a command twice. */
const again = (e: React.MouseEvent) => e.detail > 1;

type Draft = Omit<SavedCommand, "description"> & { description: string };

interface GroupDraft {
  /** Name before the change; null = a new group. */
  old: string | null;
  name: string;
  /** As typed, separated by commas. Empty = the words follow from the name. */
  words: string;
  /** Commands to add, one per line. */
  list: string;
}

/** The command vault: beside a terminal, and in the sidebar's Tools view. */
export default function CommandPanel({ library, onLibrary, target, onSend, onMany, pick, packChoices, onPackChoices, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [openId, setOpenId] = useState<string | null>(null);
  /** Sections opened or closed by hand; the others follow the host. */
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [draft, setDraft] = useState<Draft | null>(null);
  const [packs, setPacks] = useState(false);
  /** The switches inside the ready-made commands. */
  const [choosing, setChoosing] = useState(false);
  const [groupDraft, setGroupDraft] = useState<GroupDraft | null>(null);
  /** Read from a file, not stored yet. */
  const [incoming, setIncoming] = useState<CommandLibrary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);

  const hostText = target?.text ?? "";
  const sections = useMemo(() => commandSections(library.commands, library.groups, hostText, query, (group) => {
        // Only for the groups of the ready-made commands; what the user calls a group stays with its words.
        const pack = library.groups.some((g) => g.name === group) ? undefined : DEVICE_KINDS.find((k) => k.title === group);
        return pack ? kindSpeaks(target?.kind, pack) : null;
      }), [library, hostText, target?.kind, query]);
  const anyFits = sections.some((s) => s.fits);
  const same = useMemo(() => {
    const { topics, makers } = sameCommands(query);
    const shown = (kind: string) => makers.includes(kind) || DEVICE_KINDS.some((k) => k.id === kind && packShown(packChoices, k, packFits(k, target)));
    const place = (kind: string) => (packFits(DEVICE_KINDS.find((k) => k.id === kind), target) ? 0 : makers.includes(kind) ? 1 : 2);
    const order = (a: { kind: string }, b: { kind: string }) =>
      place(a.kind) - place(b.kind) || DEVICE_KINDS.findIndex((k) => k.id === a.kind) - DEVICE_KINDS.findIndex((k) => k.id === b.kind);
    return topics
      .map((topic) => {
        const commands = [...topic.commands].sort(order);
        return { ...topic, commands: commands.filter((c) => shown(c.kind)), hidden: commands.filter((c) => !shown(c.kind)) };
      })
      .filter((topic) => topic.commands.length > 0);
  }, [query, packChoices, hostText, target?.kind]);
  const isOpen = (group: string, fits: boolean) => (query.trim() ? true : (folded[group] ?? (fits || !anyFits)));

  useEffect(() => {
    if (!pick) return;
    const command = library.commands.find((c) => c.id === pick.id);
    if (!command) return;
    setQuery("");
    setDraft(null);
    setGroupDraft(null);
    setIncoming(null);
    setPacks(false);
    setFolded((f) => ({ ...f, [command.group]: true }));
    setOpenId(command.id);
  }, [pick]);
  useEffect(() => {
    if (openId) list.current?.querySelector(`[data-command="${openId}"]`)?.scrollIntoView({ block: "nearest" });
  }, [openId, pick]);

  useEscape(
    ESC.search,
    () => {
      if (draft) setDraft(null);
      else if (groupDraft) setGroupDraft(null);
      else if (incoming) setIncoming(null);
      else if (packs && choosing) setChoosing(false);
      else if (packs) setPacks(false);
      else if (query) setQuery("");
      else if (openId) setOpenId(null);
      else return false;
    },
    !!(draft || groupDraft || incoming || packs || query || openId),
  );

  async function change(call: () => Promise<CommandLibrary>): Promise<boolean> {
    setError(null);
    setNote(null);
    try {
      onLibrary(await call());
      return true;
    } catch (err) {
      setError(errorText(err));
      return false;
    }
  }

  async function save(next: Draft) {
    if (await change(() => api.commandSave([{ ...next, description: next.description || null }]))) {
      setDraft(null);
      setOpenId(next.id);
      setFolded((f) => ({ ...f, [next.group.trim()]: true }));
    }
  }

  async function remove(command: SavedCommand) {
    if (!(await confirmDelete(t("command.delete_confirm", { name: command.name })))) return;
    if (await change(() => api.commandDelete([command.id]))) setOpenId(null);
  }

  async function saveGroup(next: GroupDraft) {
    const name = next.name.trim();
    const moved = next.old !== null && next.old !== name;
    const commands = [
      ...(moved ? library.commands.filter((c) => c.group === next.old).map((c) => ({ ...c, group: name })) : []),
      ...newCommands(next, library).map((c) => ({ id: crypto.randomUUID(), ...c, description: null, group: name, risky: false })),
    ];
    const words = splitWords(next.words);
    const byName = words.join() === defaultWords(name).join();
    // A group that is joined keeps its words, unless others were typed.
    const keep = words.length === 0 && next.old !== name && library.groups.some((g) => g.name === name);
    // The words come first: if the commands cannot be stored, saving again does not double them.
    const saved = await change(async () => {
      let result = library;
      if (!keep) result = await api.commandGroupSave({ name, words: byName ? [] : words });
      if (commands.length > 0) result = await api.commandSave(commands);
      if (moved && next.old) result = await api.commandGroupSave({ name: next.old, words: [] });
      return result;
    });
    if (!saved) return;
    setGroupDraft(null);
    setPacks(false);
    setQuery("");
    setFolded((f) => ({ ...f, [name]: true }));
  }

  async function removeGroup(group: string) {
    const ids = library.commands.filter((c) => c.group === group).map((c) => c.id);
    if (!(await confirmDelete(t("command.group_delete_confirm", { group, n: ids.length })))) return;
    const removed = await change(async () => {
      await api.commandDelete(ids);
      return api.commandGroupSave({ name: group, words: [] });
    });
    if (removed) setGroupDraft(null);
  }

  async function exportGroup(group: string) {
    setError(null);
    setNote(null);
    try {
      const path = await saveFile({ defaultPath: exportName(t("command.file_name"), group), filters: [{ name: t("command.file_type"), extensions: ["json"] }] });
      if (path) setNote(t("command.file_saved", { n: await api.commandFileSave(path, group), path }));
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function readFile() {
    setError(null);
    setNote(null);
    try {
      const path = await openFile({ multiple: false, directory: false, filters: [{ name: t("command.file_type"), extensions: ["json"] }] });
      if (typeof path !== "string") return;
      const file = await api.commandFileRead(path);
      setDraft(null);
      setGroupDraft(null);
      setPacks(false);
      setIncoming(file);
    } catch (err) {
      setError(errorText(err));
    }
  }

  async function addIncoming(added: CommandLibrary) {
    const saved = await change(async () => {
      let result = await api.commandSave(added.commands);
      for (const group of added.groups) result = await api.commandGroupSave(group);
      return result;
    });
    if (!saved) return;
    const groups = [...new Set(added.commands.map((c) => c.group))];
    setIncoming(null);
    setQuery("");
    setNote(t("command.file_added", { n: added.commands.length, group: groups.join(", ") }));
    setFolded((f) => ({ ...f, ...Object.fromEntries(groups.map((g) => [g, true])) }));
  }

  async function addPack(kind: string) {
    const commands = packCommands(kind, library.commands);
    const title = DEVICE_KINDS.find((k) => k.id === kind)?.title ?? kind;
    if (await change(() => api.commandSave(commands))) {
      setNote(t("command.pack_added", { n: commands.length, group: title }));
      setFolded((f) => ({ ...f, [title]: true }));
    }
  }

  const groupNames = useMemo(() => {
    const names = new Set([...library.commands.map((c) => c.group).filter(Boolean), ...DEVICE_KINDS.filter((k) => packShown(packChoices, k, packFits(k, target))).map((k) => k.title)]);
    return [...names].sort((a, b) => a.localeCompare(b));
  }, [library, packChoices, hostText, target?.kind]);
  const newCommand = (group = sections.find((s) => s.fits)?.group ?? "") => {
    setNote(null);
    setGroupDraft(null);
    setIncoming(null);
    setDraft({ id: crypto.randomUUID(), name: "", command: "", description: "", group, risky: false });
  };
  const editGroup = (old: string | null) => {
    setNote(null);
    setDraft(null);
    setIncoming(null);
    const words = old === null ? [] : (library.groups.find((g) => g.name === old)?.words ?? defaultWords(old));
    setGroupDraft({ old, name: old ?? "", words: words.join(", "), list: "" });
  };

  return (
    <div className="flex h-full min-h-0 flex-col text-sm">
      <div className="flex shrink-0 items-center gap-1 border-b border-slate-800 p-1.5">
        <span className="mr-auto truncate px-1 font-semibold text-sky-400">{t("command.title")}</span>
        {onClose && (
          <button type="button" className={action} title={t("common.close")} aria-label={t("common.close")} onClick={onClose}>
            ×
          </button>
        )}
      </div>
      <div className="flex shrink-0 flex-wrap gap-1 px-2 pt-2">
        <button type="button" className={plain} onClick={() => newCommand()}>
          + {t("command.new")}
        </button>
        <button type="button" className={plain} title={t("command.group_new_hint")} onClick={() => editGroup(null)}>
          + {t("command.group_new")}
        </button>
        <button
          type="button"
          aria-pressed={packs && !draft && !groupDraft && !incoming}
          className={`${plain} ${packs && !draft && !groupDraft && !incoming ? "bg-slate-700" : ""}`}
          title={t("command.packs_hint")}
          onClick={() => {
            setPacks((p) => !p || !!draft || !!groupDraft || !!incoming);
            setChoosing(false);
            setIncoming(null);
            setDraft(null);
            setGroupDraft(null);
            setNote(null);
          }}
        >
          {t("command.packs")}
        </button>
        <button type="button" className={plain} title={t("command.file_open_hint")} onClick={() => void readFile()}>
          {t("command.file_open")}
        </button>
      </div>
      {error && <p className="mt-2 shrink-0 select-text bg-red-950 px-2 py-1 text-xs text-red-300">{error}</p>}
      {note && <p className="mt-2 shrink-0 select-text break-words bg-emerald-950 px-2 py-1 text-xs text-emerald-300">{note}</p>}

      {draft ? (
        <Editor draft={draft} groups={groupNames} onChange={setDraft} onSave={() => void save(draft)} onCancel={() => setDraft(null)} />
      ) : groupDraft ? (
        <GroupEditor
          draft={groupDraft}
          library={library}
          onChange={setGroupDraft}
          onSave={() => void saveGroup(groupDraft)}
          onDelete={() => groupDraft.old !== null && void removeGroup(groupDraft.old)}
          onExport={() => groupDraft.old !== null && void exportGroup(groupDraft.old)}
          onCancel={() => setGroupDraft(null)}
        />
      ) : incoming ? (
        <Incoming file={incoming} library={library} onAdd={(added) => void addIncoming(added)} onCancel={() => setIncoming(null)} />
      ) : packs ? (
        <Packs
          library={library}
          target={target}
          choices={packChoices}
          onChoices={onPackChoices}
          choosing={choosing}
          onChoosing={setChoosing}
          onAdd={(kind) => void addPack(kind)}
        />
      ) : (
        <>
          <div className="shrink-0 space-y-1 p-2">
            <input
              className={field}
              type="search"
              placeholder={t("command.search")}
              title={t("command.search_hint")}
              aria-label={t("command.search")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <p className="truncate text-[11px] text-slate-500">
              {target ? t("command.target", { title: target.title, host: target.host.host }) : t("command.no_target")}
            </p>
          </div>
          <div ref={list} className="min-h-0 flex-1 overflow-y-auto pb-2">
            {library.commands.length === 0 && (
              <div className="space-y-2 px-3 py-2 text-xs text-slate-400">
                <p>{t("command.empty")}</p>
                <button type="button" className={primary} onClick={() => setPacks(true)}>
                  {t("command.packs_open")}
                </button>
              </div>
            )}
            {library.commands.length > 0 && sections.length === 0 && same.length === 0 && <p className="px-3 py-2 text-xs text-slate-500">{t("command.no_match")}</p>}
            {sections.map(({ group, fits, commands }) => {
              const open = isOpen(group, fits);
              return (
                <section key={group} className="border-t border-slate-800/70">
                  <div className="flex items-center pr-1">
                    <button
                      type="button"
                      aria-expanded={open}
                      className="flex min-w-0 flex-1 items-center gap-1.5 px-2 py-1.5 text-left text-xs hover:bg-slate-800/60"
                      onClick={() => setFolded((f) => ({ ...f, [group]: !open }))}
                    >
                      <span className="w-2.5 shrink-0 text-[9px] text-slate-500">{open ? "▼" : "▶"}</span>
                      <span className="truncate font-medium">{group || t("command.no_group")}</span>
                      <span className="shrink-0 tabular-nums text-slate-500">{commands.length}</span>
                      {fits && <span className="shrink-0 rounded bg-emerald-900/70 px-1 text-[10px] text-emerald-300">{t("command.fits")}</span>}
                    </button>
                    <button type="button" className={action} title={t("command.add_here")} aria-label={t("command.add_here")} onClick={() => newCommand(group)}>
                      +
                    </button>
                    {group && (
                      <button type="button" className={action} title={t("command.group_edit_hint")} onClick={() => editGroup(group)}>
                        {t("command.edit")}
                      </button>
                    )}
                  </div>
                  {open &&
                    commands.map((command) => (
                      <div key={command.id} data-command={command.id} className={openId === command.id ? "bg-slate-800/50" : ""}>
                        <button
                          type="button"
                          aria-expanded={openId === command.id}
                          className="block w-full px-2 py-1 pl-6 text-left hover:bg-slate-800"
                          title={command.command}
                          onClick={() => setOpenId(openId === command.id ? null : command.id)}
                        >
                          <span className="flex items-center gap-1 text-xs">
                            <span className="truncate">{command.name}</span>
                            {(command.risky || riskyPart(command.command)) && (
                              <span className="shrink-0 text-amber-400" title={t("command.risky")}>
                                ⚠
                              </span>
                            )}
                          </span>
                          {openId !== command.id && <code className="block truncate text-[11px] text-slate-500">{command.command}</code>}
                        </button>
                        {openId === command.id && (
                          <Runner
                            command={command}
                            target={target}
                            onSend={onSend}
                            onMany={onMany}
                            onSame={() => setQuery(command.command)}
                            onEdit={() => setDraft({ ...command, description: command.description ?? "" })}
                            onDelete={() => void remove(command)}
                          />
                        )}
                      </div>
                    ))}
                </section>
              );
            })}
            {same.length > 0 && (
              <section data-same className="border-t border-slate-800/70">
                <p className="px-2 pb-1 pt-2 text-[11px] uppercase tracking-wide text-slate-500">{t("command.same")}</p>
                {same.map((topic, i) => (
                  <Counterparts key={topic.id} topic={topic} startOpen={i === 0} openId={openId} onOpen={setOpenId} target={target} onSend={onSend} onMany={onMany} />
                ))}
              </section>
            )}
          </div>
        </>
      )}
    </div>
  );
}

interface CounterpartsProps {
  topic: SameTopic & { hidden: SameTopic["commands"] };
  startOpen: boolean;
  openId: string | null;
  onOpen: (id: string | null) => void;
  target: CommandTarget | null;
  onSend: Props["onSend"];
  onMany: Props["onMany"];
}

/** One topic (`ARP table`) and the command of every maker for it. */
function Counterparts({ topic, startOpen, openId, onOpen, target, onSend, onMany }: CounterpartsProps) {
  const [toggled, setToggled] = useState<boolean | null>(null);
  const [all, setAll] = useState(false);
  const open = toggled ?? startOpen;
  return (
    <div data-topic={topic.id}>
      <button type="button" aria-expanded={open} className="flex w-full items-center gap-1.5 px-2 py-1.5 text-left text-xs hover:bg-slate-800/60" onClick={() => setToggled(!open)}>
        <span className="w-2.5 shrink-0 text-[9px] text-slate-500">{open ? "\u25bc" : "\u25b6"}</span>
        <span className="truncate font-medium">{topic.title}</span>
      </button>
      {open &&
        [...topic.commands, ...(all ? topic.hidden : [])].map(({ kind, command }) => (
          <div key={command.id} data-maker={kind} className={openId === command.id ? "bg-slate-800/50" : ""}>
            <button
              type="button"
              aria-expanded={openId === command.id}
              className="block w-full px-2 py-1 pl-6 text-left hover:bg-slate-800"
              title={command.command}
              onClick={() => onOpen(openId === command.id ? null : command.id)}
            >
              <span className="flex items-center gap-1.5 text-xs">
                <span className="truncate">{command.group}</span>
                {packFits(DEVICE_KINDS.find((k) => k.id === kind), target) && (
                  <span className="shrink-0 rounded bg-emerald-900/70 px-1 text-[10px] text-emerald-300">{t("command.fits")}</span>
                )}
              </span>
              {openId !== command.id && <code className="block truncate text-[11px] text-sky-300">{command.command}</code>}
            </button>
            {openId === command.id && <Runner command={command} target={target} onSend={onSend} onMany={onMany} />}
          </div>
        ))}
      {open && topic.hidden.length > 0 && (
        <button type="button" className={`${action} ml-5`} onClick={() => setAll((a) => !a)}>
          {all ? t("command.same_less") : t("command.same_more", { n: new Set(topic.hidden.map((c) => c.kind)).size })}
        </button>
      )}
    </div>
  );
}

interface RunnerProps {
  command: SavedCommand;
  target: CommandTarget | null;
  onSend: (text: string, run: boolean) => SendResult | Promise<SendResult>;
  onMany: Props["onMany"];
  /** Look for the command of other makers. Missing = already there. */
  onSame?: () => void;
  /** Missing for commands that are not in the vault. */
  onEdit?: () => void;
  onDelete?: () => void;
}

/** Parameters, preview and the two ways to send one command. */
function Runner({ command, target, onSend, onMany, onSame, onEdit, onDelete }: RunnerProps) {
  const params = useMemo(() => commandParams(command.command), [command.command]);
  /** Typed here; what is not typed comes from the connection or the default. */
  const [typed, setTyped] = useState<CommandValues>(() => remembered.get(command.id) ?? {});
  /** Exactly what was asked about: another host or text needs a new answer. */
  const [asked, setAsked] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const refuse = useRef<HTMLButtonElement>(null);

  const values: CommandValues = Object.fromEntries(params.map((p) => [p.name, typed[p.name] ?? startValue(p, target?.host ?? null)]));
  const missing = missingParams(command.command, values);
  const text = fillCommand(command.command, values);
  const danger = riskyPart(text);
  const hasSame = useMemo(() => !!onSame && !command.command.includes("\n") && sameCommands(command.command).topics.length > 0, [command.command, !onSame]);
  const question = JSON.stringify([target?.key, text]);
  const asking = asked === question;

  useEffect(() => {
    if (asking) refuse.current?.focus();
  }, [asking]);

  // A secret or address typed for one host does not go to the next one.
  const forHost = (values: CommandValues) => Object.fromEntries(params.filter((p) => !p.secret && !p.from && values[p.name] !== undefined).map((p) => [p.name, values[p.name]]));
  useEffect(() => setTyped(forHost), [target?.key]);

  function type(name: string, value: string, secret: boolean) {
    const next = { ...typed, [name]: value };
    setTyped(next);
    setHint(null);
    if (secret) return;
    remembered.set(command.id, forHost(next));
  }

  async function send(run: boolean, confirmed = false) {
    if (!target) return;
    setHint(null);
    if (missing.length > 0) {
      form.current?.querySelector<HTMLInputElement>(`[name="${CSS.escape(missing[0])}"]`)?.focus();
      return;
    }
    if (run && (danger || command.risky) && !confirmed) {
      setAsked(question);
      return;
    }
    setAsked(null);
    const result = await onSend(text, run);
    if (result === "lines") setHint(t("command.multiline"));
    else if (result === "pager") setHint(t("command.pager"));
    else if (result === "busy") setHint(t("paste.busy"));
    else if (result === "sent") setTyped((v) => Object.fromEntries(Object.entries(v).filter(([name]) => !params.some((p) => p.secret && p.name === name))));
  }

  return (
    <form
      ref={form}
      className="space-y-2 px-2 pb-2 pl-6"
      autoComplete="off"
      onSubmit={(e) => {
        e.preventDefault();
        void send(true);
      }}
    >
      {command.description && <p className="select-text whitespace-pre-wrap text-xs text-slate-400">{command.description}</p>}
      {params.map((p) => (
        <label key={p.name} className="flex items-center gap-2 text-xs">
          <span className="w-20 shrink-0 truncate text-slate-400" title={p.name}>
            {p.name}
          </span>
          <input
            name={p.name}
            className={field}
            type={p.secret ? "password" : "text"}
            autoComplete="off"
            spellCheck={false}
            value={values[p.name]}
            onChange={(e) => type(p.name, e.target.value, p.secret)}
          />
        </label>
      ))}
      <pre className="max-h-40 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-slate-800 bg-slate-950 p-1.5 font-mono text-[11px] text-slate-200">
        {fillCommand(command.command, values, true)}
      </pre>
      {params.some((p) => p.secret) && <p className="text-[11px] text-amber-400">{t("command.secret_hint")}</p>}
      {hasShellCharacters(values) && <p className="text-[11px] text-amber-400">{t("command.shell_hint")}</p>}
      {hint && <p className="text-[11px] text-amber-400">{hint}</p>}
      {asking && target ? (
        <div role="alertdialog" aria-label={t("command.risky")} className="space-y-1.5 rounded-md border border-red-500/60 bg-red-950/60 p-2 text-xs">
          <p>
            {t("command.confirm", { title: target.title, host: target.host.host })}
            {danger && (
              <>
                {" "}
                {t("command.risky_part")} <code className="rounded bg-black/40 px-1 text-red-300">{danger}</code>
              </>
            )}
          </p>
          <div className="flex justify-end gap-1">
            <button ref={refuse} type="button" className={plain} onClick={() => setAsked(null)}>
              {t("common.cancel")}
            </button>
            <button type="button" className="rounded-md bg-red-700 px-2 py-1 text-xs font-medium text-white hover:bg-red-600" onClick={(e) => again(e) || void send(true, true)}>
              {t("command.run_anyway")}
            </button>
          </div>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-1">
          {onEdit && (
            <button type="button" className={action} onClick={onEdit}>
              {t("command.edit")}
            </button>
          )}
          {onDelete && (
            <button type="button" className={action} onClick={onDelete}>
              {t("common.delete")}
            </button>
          )}
          {onSame && hasSame && (
            <button type="button" className={action} title={t("command.same_hint")} onClick={onSame}>
              {t("command.same_open")}
            </button>
          )}
          <span className="mr-auto text-slate-400">{!params.some((p) => p.secret) && missing.length === 0 && <CopyButton text={text} />}</span>
          {onMany && (
            <button type="button" className={plain} title={t("run.many_hint")} onClick={() => onMany({ text: command.command, values: forHost(typed), risky: command.risky })}>
              {t("run.many")}
            </button>
          )}
          <button type="button" className={plain} disabled={!target} title={t("command.insert_hint")} onClick={(e) => again(e) || void send(false)}>
            {t("command.insert")}
          </button>
          <button type="submit" className={primary} disabled={!target} onClick={(e) => again(e) && e.preventDefault()}>
            {danger || command.risky ? "⚠ " : ""}
            {t("command.run")}
          </button>
        </div>
      )}
    </form>
  );
}

interface EditorProps {
  draft: Draft;
  groups: string[];
  onChange: (draft: Draft) => void;
  onSave: () => void;
  onCancel: () => void;
}

function Editor({ draft, groups, onChange, onSave, onCancel }: EditorProps) {
  const listId = useId();
  const params = commandParams(draft.command);
  const danger = riskyPart(draft.command);
  return (
    <form
      className="min-h-0 flex-1 space-y-2 overflow-y-auto p-2 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        onSave();
      }}
    >
      <label className="block text-slate-400">
        {t("command.name")}
        <input autoFocus className={`${field} mt-1 text-slate-100`} maxLength={120} value={draft.name} onChange={(e) => onChange({ ...draft, name: e.target.value })} />
      </label>
      <label className="block text-slate-400">
        {t("command.group")}
        <input
          className={`${field} mt-1 text-slate-100`}
          list={listId}
          maxLength={120}
          placeholder={t("command.group_hint")}
          value={draft.group}
          onChange={(e) => onChange({ ...draft, group: e.target.value })}
        />
        <datalist id={listId}>
          {groups.map((g) => (
            <option key={g} value={g} />
          ))}
        </datalist>
      </label>
      <label className="block text-slate-400">
        {t("command.text")}
        <textarea
          className={`${field} mt-1 h-28 font-mono text-slate-100`}
          spellCheck={false}
          placeholder="docker logs --tail {{lines=100}} {{container}}"
          value={draft.command}
          onChange={(e) => onChange({ ...draft, command: e.target.value })}
        />
      </label>
      <p className="text-[11px] leading-relaxed text-slate-500">
        {params.length > 0 ? t("command.params_found", { list: params.map((p) => (p.fallback ? `${p.name} (${p.fallback})` : p.name)).join(", ") }) : t("command.params_help")}
      </p>
      <label className="block text-slate-400">
        {t("command.description")}
        <textarea className={`${field} mt-1 h-14 text-slate-100`} maxLength={2000} value={draft.description} onChange={(e) => onChange({ ...draft, description: e.target.value })} />
      </label>
      <label className="flex items-start gap-2">
        <input type="checkbox" className="mt-0.5" checked={draft.risky || !!danger} disabled={!!danger} onChange={(e) => onChange({ ...draft, risky: e.target.checked })} />
        <span>
          {t("command.risky_ask")}
          {danger && (
            <span className="block text-[11px] text-amber-400">
              {t("command.risky_part")} <code>{danger}</code>
            </span>
          )}
        </span>
      </label>
      <div className="flex justify-end gap-1">
        <button type="button" className={plain} onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button type="submit" className={primary} disabled={!draft.name.trim() || !draft.command.trim()}>
          {t("common.save")}
        </button>
      </div>
    </form>
  );
}

const splitWords = (text: string) => text.split(/[,\s]+/).filter(Boolean);

/** The commands of the list that the group does not have yet. */
function newCommands(draft: GroupDraft, library: CommandLibrary) {
  const known = new Set(library.commands.filter((c) => c.group === draft.name.trim() || c.group === draft.old).map((c) => c.command));
  return parseCommandList(draft.list).filter((c) => !known.has(c.command) && known.add(c.command));
}

interface GroupEditorProps {
  draft: GroupDraft;
  library: CommandLibrary;
  onChange: (draft: GroupDraft) => void;
  onSave: () => void;
  onDelete: () => void;
  onExport: () => void;
  onCancel: () => void;
}

/** A group of the user's own: name, the hosts it is for, and many commands in one go. */
function GroupEditor({ draft, library, onChange, onSave, onDelete, onExport, onCancel }: GroupEditorProps) {
  const added = newCommands(draft, library);
  const name = draft.name.trim();
  const stored = library.commands.some((c) => c.group === draft.old);
  const joins = name !== draft.old && library.commands.some((c) => c.group === name && name !== "");
  return (
    <form
      className="min-h-0 flex-1 space-y-2 overflow-y-auto p-2 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        onSave();
      }}
    >
      <label className="block text-slate-400">
        {t("command.group_name")}
        <input
          autoFocus
          name="group"
          className={`${field} mt-1 text-slate-100`}
          maxLength={120}
          placeholder={t("command.group_name_hint")}
          value={draft.name}
          onChange={(e) => onChange({ ...draft, name: e.target.value })}
        />
      </label>
      {joins && <p className="text-[11px] text-amber-400">{t("command.group_joins")}</p>}
      <label className="block text-slate-400">
        {t("command.words_label")}
        <input
          name="words"
          className={`${field} mt-1 text-slate-100`}
          placeholder={defaultWords(name).join(", ")}
          value={draft.words}
          onChange={(e) => onChange({ ...draft, words: e.target.value })}
        />
      </label>
      <p className="text-[11px] leading-relaxed text-slate-500">{t("command.words_text")}</p>
      <label className="block text-slate-400">
        {t(draft.old === null ? "command.list" : "command.list_more")}
        <textarea
          name="list"
          className={`${field} mt-1 h-36 whitespace-pre font-mono text-slate-100`}
          spellCheck={false}
          placeholder={t("command.list_example")}
          value={draft.list}
          onChange={(e) => onChange({ ...draft, list: e.target.value })}
        />
      </label>
      <p className="text-[11px] leading-relaxed text-slate-500">{t("command.list_text")}</p>
      {added.length > 0 && (
        <div className="rounded-md border border-slate-800">
          <p className="px-2 py-1 text-slate-400">{t("command.list_found", { n: added.length })}</p>
          <ul className="max-h-40 space-y-1 overflow-y-auto border-t border-slate-800 px-2 py-1.5">
            {added.map((c) => (
              <li key={c.command}>
                {c.name}
                {riskyPart(c.command) && (
                  <span className="text-amber-400" title={t("command.risky")}>
                    {" "}
                    ⚠
                  </span>
                )}
                {c.name !== c.command && <code className="block break-all text-[11px] text-slate-500">{c.command}</code>}
              </li>
            ))}
          </ul>
        </div>
      )}
      {draft.old !== null && stored && (
        <div className="space-y-1 border-t border-slate-800 pt-2">
          <button type="button" className={plain} onClick={onExport}>
            {t("command.file_export")}
          </button>
          <p className="text-[11px] leading-relaxed text-slate-500">{t("command.file_export_text")}</p>
        </div>
      )}
      <div className="flex gap-1">
        {draft.old !== null && (
          <button type="button" className={action} onClick={onDelete}>
            {t("command.group_delete")}
          </button>
        )}
        <button type="button" className={`${plain} ml-auto`} onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button type="submit" className={primary} disabled={!name || (draft.old === null && added.length === 0)}>
          {t("common.save")}
        </button>
      </div>
    </form>
  );
}

interface IncomingProps {
  file: CommandLibrary;
  library: CommandLibrary;
  onAdd: (added: CommandLibrary) => void;
  onCancel: () => void;
}

/** The commands of a file, to be read before they are stored. */
function Incoming({ file, library, onAdd, onCancel }: IncomingProps) {
  const added = newFromFile(file, library);
  const known = file.commands.length - added.commands.length;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 p-2 text-xs">
      <p className="text-slate-400">{t("command.file_text")}</p>
      {known > 0 && <p className="text-slate-500">{t("command.file_known", { n: known })}</p>}
      <div className="min-h-0 flex-1 overflow-y-auto">
        {commandSections(added.commands, added.groups, "", "").map(({ group, commands }) => (
          <section key={group} className="mb-2 rounded-md border border-slate-800">
            <p className="flex gap-1.5 px-2 py-1.5">
              <span className="truncate font-medium">{group}</span>
              <span className="tabular-nums text-slate-500">{commands.length}</span>
            </p>
            <ul className="space-y-1 border-t border-slate-800 px-2 py-1.5">
              {commands.map((c) => (
                <li key={c.id}>
                  {c.name}
                  {(c.risky || riskyPart(c.command)) && (
                    <span className="text-amber-400" title={t("command.risky")}>
                      {" "}
                      ⚠
                    </span>
                  )}
                  <code className="block select-text whitespace-pre-wrap break-all text-[11px] text-slate-500">{c.command}</code>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
      <div className="flex shrink-0 justify-end gap-1">
        <button type="button" className={plain} onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button type="button" className={primary} disabled={added.commands.length === 0} onClick={() => onAdd(added)}>
          {t("command.pack_add", { n: added.commands.length })}
        </button>
      </div>
    </div>
  );
}

interface PacksProps {
  library: CommandLibrary;
  target: CommandTarget | null;
  choices: PackChoices;
  onChoices: (next: PackChoices) => void;
  choosing: boolean;
  onChoosing: (on: boolean) => void;
  onAdd: (kind: string) => void;
}

/** The ready-made commands by category, only the device types that are switched on. */
function Packs({ library, target, choices, onChoices, choosing, onChoosing, onAdd }: PacksProps) {
  const off = DEVICE_KINDS.filter((k) => !packIsOn(choices, k)).length;
  const sections = CATEGORIES.map((category) => ({
    category,
    packs: DEVICE_KINDS.filter((k) => k.category === category && packShown(choices, k, packFits(k, target)))
      .map((kind) => ({ kind, fits: packFits(kind, target), commands: PACKS.find((p) => p.kind === kind.id)?.commands ?? [], missing: packCommands(kind.id, library.commands) }))
      .sort((a, b) => Number(b.fits) - Number(a.fits)),
  }))
    .filter((s) => s.packs.length > 0)
    .sort((a, b) => Number(b.packs[0].fits) - Number(a.packs[0].fits));
  return (
    <div className="min-h-0 flex-1 space-y-2 overflow-y-auto p-2 text-xs">
      <p className="text-slate-400">{t(choosing ? "pack.text" : "command.packs_text")}</p>
      <button type="button" className={choosing ? primary : plain} onClick={() => onChoosing(!choosing)}>
        {choosing ? t("pack.back") : off > 0 ? t("pack.choose_off", { n: off }) : t("pack.choose")}
      </button>
      {choosing && <PackSwitches choices={choices} onChange={onChoices} />}
      {!choosing && sections.length === 0 && <p className="text-slate-500">{t("pack.none")}</p>}
      {!choosing &&
        sections.map(({ category, packs }) => (
          <section key={category} data-category={category} className="space-y-1.5">
            <h3 className="pt-1 text-[11px] uppercase tracking-wide text-slate-500">{t(`pack.${category}`)}</h3>
            {packs.map(({ kind, fits, commands, missing }) => (
              <details key={kind.id} data-pack={kind.id} className="group/pack rounded-md border border-slate-800">
                <summary className="flex cursor-pointer items-center gap-1.5 px-2 py-1.5 hover:bg-slate-800/60">
                  <span className="w-2.5 shrink-0 text-[9px] text-slate-500 group-open/pack:rotate-90">▶</span>
                  <span className="truncate font-medium" title={kind.models}>
                    {kind.title}
                  </span>
                  <span className="tabular-nums text-slate-500">{commands.length}</span>
                  {fits && <span className="shrink-0 rounded bg-emerald-900/70 px-1 text-[10px] text-emerald-300">{t("command.fits")}</span>}
                  <button
                    type="button"
                    className={`${plain} ml-auto shrink-0`}
                    disabled={missing.length === 0}
                    onClick={(e) => {
                      e.preventDefault();
                      onAdd(kind.id);
                    }}
                  >
                    {missing.length === 0 ? t("command.pack_done") : t("command.pack_add", { n: missing.length })}
                  </button>
                </summary>
                <ul className="space-y-1 border-t border-slate-800 px-2 py-1.5">
                  {commands.map((c) => (
                    <li key={c.command}>
                      {c.name}
                      <code className="block select-text break-all text-[11px] text-slate-500">{c.command}</code>
                      {c.description && <span className="block text-[11px] text-slate-500">{c.description}</span>}
                    </li>
                  ))}
                </ul>
              </details>
            ))}
          </section>
        ))}
    </div>
  );
}
