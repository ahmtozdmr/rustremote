import type { SavedCommand } from "./api";
import { DEVICE_KINDS } from "./commands";
import data from "./data/commandPacks.json";
import { getLang, packText } from "./i18n";
import { findSame, type PackCommand, type PackData, type Texts } from "./packs";

const DATA: PackData = data;

const inLang = (texts: Texts) => texts[getLang()] ?? packText(texts.en) ?? texts.en;

/** Parameter names in the user's language: `{{lines=50}}`, `{{sat\u0131r=50}}`. */
function translated(command: string): string {
  return command.replace(/\{\{([a-z]+)/g, (whole, name: string) => {
    const names = DATA.params[name];
    return names ? `{{${inLang(names)}` : whole;
  });
}

const read = (c: PackCommand) => ({
  name: inLang({ en: c.en, tr: c.tr }),
  command: translated(c.command),
  description: c.note ? inLang(c.note) : null,
});

/** Ready-made commands per device type; they only read. */
export const PACKS = DATA.packs.map((pack) => ({
  kind: pack.kind,
  get commands() {
    return pack.commands.map(read);
  },
}));

const titleOf = (kind: string) => DEVICE_KINDS.find((k) => k.id === kind)?.title ?? kind;
const stored = (c: ReturnType<typeof read>, id: string, group: string): SavedCommand => ({ id, name: c.name, command: c.command, description: c.description, group, risky: false });

/** Commands of a pack to use as they are; the ids only tell them apart on the screen. */
export const readyCommands = (kind: string): SavedCommand[] =>
  (PACKS.find((p) => p.kind === kind)?.commands ?? []).map((c) => stored(c, `ready/${kind}/${c.command}`, titleOf(kind)));

/** Commands of a pack that are not in the vault yet, ready to be stored. */
export function packCommands(kind: string, existing: SavedCommand[]): SavedCommand[] {
  const known = new Set(existing.filter((c) => c.group === titleOf(kind)).map((c) => c.command));
  return readyCommands(kind)
    .filter((c) => !known.has(c.command))
    .map((c) => ({ ...c, id: crypto.randomUUID() }));
}

export interface SameTopic {
  id: string;
  title: string;
  /** Not in the vault: the ids only tell them apart on the screen. */
  commands: { kind: string; command: SavedCommand }[];
}

/** The typed command as other makers write it. */
export function sameCommands(query: string): { topics: SameTopic[]; makers: string[] } {
  const { topics, makers } = findSame(DATA, query);
  return {
    makers,
    topics: topics.map((id) => ({
      id,
      title: inLang(DATA.topics[id]),
      commands: DATA.packs.flatMap((pack) =>
        pack.commands.filter((c) => c.same?.includes(id)).map((c) => ({ kind: pack.kind, command: stored(read(c), `${id}/${pack.kind}/${c.command}`, titleOf(pack.kind)) })),
      ),
    })),
  };
}
