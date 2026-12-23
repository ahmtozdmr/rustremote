import type { SavedCommand } from "./api";
import { DEVICE_KINDS } from "./commands";
import data from "./data/commandPacks.json";
import { getLang } from "./i18n";

type Texts = Record<string, string>;
interface PackCommand {
  en: string;
  tr: string;
  command: string;
  note?: Texts;
}

const inLang = (texts: Texts) => texts[getLang()] ?? texts.en;

/** Parameter names in the user's language: `{{lines=50}}`, `{{sat\u0131r=50}}`. */
function translated(command: string): string {
  return command.replace(/\{\{([a-z]+)/g, (whole, name: string) => {
    const names = (data.params as Record<string, Texts>)[name];
    return names ? `{{${inLang(names)}` : whole;
  });
}

const read = (c: PackCommand) => ({
  name: inLang(c as unknown as Texts),
  command: translated(c.command),
  description: c.note ? inLang(c.note) : null,
});

/** Ready-made commands per device type; they only read. */
export const PACKS = data.packs.map((pack) => ({
  kind: pack.kind,
  get commands() {
    return (pack.commands as PackCommand[]).map(read);
  },
}));

/** Commands of a pack that are not in the vault yet, ready to be stored. */
export function packCommands(kind: string, existing: SavedCommand[]): SavedCommand[] {
  const group = DEVICE_KINDS.find((k) => k.id === kind)?.title ?? kind;
  const known = new Set(existing.filter((c) => c.group === group).map((c) => c.command));
  const pack = PACKS.find((p) => p.kind === kind);
  return (pack?.commands ?? [])
    .filter((c) => !known.has(c.command))
    .map((c) => ({ id: crypto.randomUUID(), name: c.name, command: c.command, description: c.description, group, risky: false }));
}
