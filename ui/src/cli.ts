// What the command line of a device or a server shows: prompt, question, refusal.
// Everything here errs on the side of "not understood", because the callers then
// stop and show the text instead of sending more. Plain logic, also run by
// `npm --prefix ui test`.
import { waitsForKey } from "./commands.ts";

/**
 * `exec` = nothing is changed here, `config` = lines change the configuration,
 * `uncommitted` = Huawei's `[*…]`, changes that wait for a commit, `shell` = a server.
 */
export type PromptMode = "exec" | "config" | "uncommitted" | "shell";

export type PromptShape = "angle" | "square" | "user" | "plain" | "forti" | "shell";

export interface Prompt {
  name: string;
  mode: PromptMode;
  shape: PromptShape;
  /** What follows the prompt, without the space between them. */
  rest: string;
}

const NAME = "[\\p{L}\\p{N}][\\p{L}\\p{N}_.-]{0,62}";
const re = (source: string) => new RegExp(source, "u");

// oper@pve1:~$  /  (venv) root@pve1:/etc#
const SHELL_COLON = re(`^(?:\\([\\w.-]+\\) ?)?[\\w.-]+@(${NAME}):[^$#%>]*[$#%](?: (.*))?$`);
// [oper@db1 log]$
const SHELL_BRACKET = re(`^\\[[\\w.-]+@(${NAME}) [^\\]]*\\] ?[$#%](?: (.*))?$`);
// ops@sw1> , admin@PA-220(active)#
const USER = re(`^[\\w.-]+@(${NAME})(?:\\([\\w-]+\\))?([>#%])(.*)$`);
// <HUAWEI>
const ANGLE = re(`^<(${NAME})>(.*)$`);
// [HUAWEI], [~sw1-Vlanif10], [*sw1-GE1/0/1]
const SQUARE = re(`^\\[([~*]?)([\\p{L}\\p{N}][\\p{L}\\p{N}_./:-]{0,100})\\](.*)$`);
// FGT60F # , FGT60F (global) # , FGT60F (port1) $
const FORTI = re(`^(${NAME})((?: \\([^()]{1,60}\\))*) ([#$]) ?(.*)$`);
// sw1>, sw1#, sw1(config-if)#, RP/0/RP0/CPU0:xr1#
const PLAIN = re(`^(?:[\\w/]+:)?(${NAME})(\\([\\w ./:-]{1,60}\\))?([>#])(.*)$`);

/** Words in square brackets that are part of an answer and no Huawei view. */
const NOT_A_VIEW = /^(edit|ok|yes|no|y|n|confirm|done|failed|fail|error|warning|info)$/i;

/** The prompt a line begins with. Text can look like one: see {@link waitingPrompt}. */
export function parsePrompt(line: string): Prompt | null {
  const text = line.trimEnd();
  const make = (name: string, mode: PromptMode, shape: PromptShape, rest: string | undefined): Prompt => ({ name, mode, shape, rest: (rest ?? "").trim() });
  let m = SHELL_COLON.exec(text) ?? SHELL_BRACKET.exec(text);
  if (m) return make(m[1]!, "shell", "shell", m[2]);
  m = USER.exec(text);
  if (m) return make(m[1]!, m[2] === "#" ? "config" : m[2] === ">" ? "exec" : "shell", "user", m[3]);
  m = ANGLE.exec(text);
  if (m) return make(m[1]!, "exec", "angle", m[2]);
  m = SQUARE.exec(text);
  if (m) return NOT_A_VIEW.test(m[2]!) ? null : make(m[2]!, m[1] === "*" ? "uncommitted" : "config", "square", m[3]);
  m = FORTI.exec(text);
  if (m) return make(m[1]!, m[2] ? "config" : "exec", "forti", m[4]);
  m = PLAIN.exec(text);
  if (m) return make(m[1]!, m[2]?.startsWith("(conf") ? "config" : "exec", "plain", m[4]);
  return null;
}

/** The line of the cursor is a prompt with nothing typed behind it. */
export function waitingPrompt(line: string): Prompt | null {
  if (waitsForKey(line, false) || isQuestion(line)) return null;
  const prompt = parsePrompt(line);
  return prompt?.rest === "" ? prompt : null;
}

/** `Continue? [Y/N]:`, `Password:`, `Proceed with reload? [confirm]`. */
export function isQuestion(line: string): boolean {
  const text = line.trim().toLowerCase();
  return /[?:]$/.test(text) || /(\[confirm\]|\[y\/n\]|\(y\/n\)|\[yes\/no\]|\(yes\/no\)|\[no\]|\[yes\])[: ]*$/.test(text);
}

/** Two prompts of one device. In Huawei's views the name is followed by `-` and the view. */
export function sameDevice(a: Prompt, b: Prompt): boolean {
  if (a.name === b.name) return true;
  const view = (p: Prompt) => p.shape === "square";
  if (view(a) && view(b)) {
    const first = /^[^-]+-/.exec(a.name)?.[0];
    return (!!first && b.name.startsWith(first)) || b.name.startsWith(`${a.name}-`) || a.name.startsWith(`${b.name}-`);
  }
  return (view(b) && b.name.startsWith(`${a.name}-`)) || (view(a) && a.name.startsWith(`${b.name}-`));
}

/** `%SYS-5-CONFIG_I:`, also behind a time: written by the device at any moment, no answer. */
const LOG_LINE = /^(?:[*.]?\w{3}\s+\d+\s.*?:\s*)?%[A-Z][A-Z0-9_]*(?:-[A-Z0-9_]+)*-\d-[A-Z0-9_]+:/;

const REFUSED = [
  // Cisco and those like it answer with a percent sign; what starts with a space is `% Invalid input`.
  /^%\s?[A-Za-z]/,
  /^(error|warning)\b/i,
  /^(invalid|unknown|unrecognized|unrecognised|ambiguous|incomplete|illegal|bad|missing|unable|cannot|can't|failed|failure|not allowed|permission denied|access denied)\b/i,
  /^(syntax|server|validation|input|value|object|command) (\w+ )?(error|fail(ed)?|rejected)\b/i,
  /^command authorization failed/i,
  /\b(parse|operator) error\b/i,
  /\bfail!/i,
  /\bentry not found\b/i,
  /\bdiscard the setting\b/i,
  /: (command )?not found$/i,
  /^-?(ba|z|da|k)?sh: /,
];

/** The line of an answer that says the command was not accepted, null if there is none. */
export function refusal(lines: string[]): string | null {
  for (const [at, line] of lines.entries()) {
    const text = line.trim();
    // Every maker marks the place of a mistake like this; the reason follows.
    if (text === "^") return lines.slice(at + 1).find((l) => l.trim())?.trim() ?? "^";
    if (text && !LOG_LINE.test(text) && REFUSED.some((pattern) => pattern.test(text))) return text;
  }
  return null;
}
