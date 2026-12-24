// Which ready-made packs are shown, and one command in the words of other makers.
// Plain logic, also run by `npm --prefix ui test`.
import { DEVICE_KINDS, groupFits, type DeviceKind } from "./commands.ts";
import { fold } from "./search.ts";

/** Order in the lists. */
export const CATEGORIES = ["network", "system", "database"] as const;
export type Category = (typeof CATEGORIES)[number];

/** On or off by pack id or category; what is missing follows the category, then the default. */
export type PackChoices = Record<string, boolean>;

export function packIsOn(choices: PackChoices, kind: DeviceKind): boolean {
  return choices[kind.id] ?? choices[kind.category] ?? !kind.off;
}

/** Packs that are off only because nobody chose still show up for a host they are made for. */
export function packShown(choices: PackChoices, kind: DeviceKind, hostText: string): boolean {
  const chosen = choices[kind.id] ?? choices[kind.category];
  return chosen ?? (!kind.off || groupFits(kind.words, hostText));
}

export const withPack = (choices: PackChoices, id: string, on: boolean): PackChoices => ({ ...choices, [id]: on });

/** A whole category, also for packs that come with later versions. */
export function withCategory(choices: PackChoices, category: Category, on: boolean): PackChoices {
  const inside = new Set(DEVICE_KINDS.filter((k) => k.category === category).map((k) => k.id));
  return { ...Object.fromEntries(Object.entries(choices).filter(([id]) => !inside.has(id))), [category]: on };
}

export type Texts = Record<string, string>;

export interface PackCommand {
  en: string;
  tr: string;
  command: string;
  note?: Texts;
  /** Topics that other makers have a command for as well. */
  same?: string[];
  /** Other ways to write it on the device; found, never shown. */
  aka?: string[];
}

export interface PackData {
  params: Record<string, Texts>;
  topics: Record<string, Texts>;
  packs: { kind: string; commands: PackCommand[] }[];
}

const VALUE = "{{}}";

/** Words of a command; a parameter is one word that stands for any value. */
const commandWords = (text: string) =>
  fold(text.replace(/\{\{[^}]*\}\}/g, VALUE))
    .split(/\s+/)
    .map((w) => w.replace(/^\//, ""))
    .filter(Boolean);

/**
 * How many words of the command were typed, each at least with its beginning as
 * devices accept it (`sh ip int br`). 0 = another command. More words may follow.
 */
function typedWords(query: string[], command: string[]): number {
  let same = 0;
  for (let i = 0; i < Math.min(query.length, command.length); i++) {
    if (query[i] === VALUE || command[i] === VALUE) continue;
    if (!command[i].startsWith(query[i])) return 0;
    same++;
  }
  return same;
}

export interface SameCommands {
  /** Ids of `PackData.topics`, in their order. */
  topics: string[];
  /** Device types the search names, not part of the command. */
  makers: string[];
}

/** What other makers call the command (or the topic) that was typed. */
export function findSame(data: PackData, query: string): SameCommands {
  const makers: string[] = [];
  const words = commandWords(query).filter((word) => {
    const named = word.length > 2 ? DEVICE_KINDS.filter((k) => k.category === "network" && k.words.includes(word)) : [];
    makers.push(...named.map((k) => k.id).filter((id) => !makers.includes(id)));
    return named.length === 0;
  });
  const commands = data.packs.flatMap((p) => p.commands).filter((c) => c.same);
  const listed = (found: Set<string>) => ({ topics: Object.keys(data.topics).filter((id) => found.has(id)), makers });

  // As a command: at least two of its words, and the closest ones only.
  const scored = commands.map((c) => ({ same: c.same ?? [], score: Math.max(...[c.command, ...(c.aka ?? [])].map((text) => typedWords(words, commandWords(text)))) }));
  const best = Math.max(0, ...scored.map((s) => s.score));
  if (best > 1) {
    // The first topic of a command is what it is for; the others count if every match has them.
    const matches = scored.filter((s) => s.score === best).map((s) => s.same);
    return listed(new Set(matches.flatMap((same) => same.filter((id, i) => i === 0 || matches.every((m) => m.includes(id))))));
  }

  // As a topic, or as a word that only some makers use for it.
  if (words.length === 0 || words.some((w) => w.length < 3)) return listed(new Set());
  const covers = (texts: string[]) => words.every((w) => texts.some((text) => text.startsWith(w)));
  const split = (text: string) => fold(text).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const named = Object.entries(data.topics).filter(([, texts]) => Object.values(texts).some((text) => covers(split(text))));
  if (named.length > 0) return listed(new Set(named.map(([id]) => id)));
  // Not the first word: `show` is in all of them.
  return listed(new Set(commands.filter((c) => covers(commandWords(c.command.split("|")[0]).slice(1))).flatMap((c) => c.same ?? [])));
}
