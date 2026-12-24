// Pasting several lines into a terminal: what is asked first, and sending line by
// line. The next line goes out only when the device shows its own prompt again.
// Whatever else it shows stops the paste, because a line sent into a question or
// after a refused line can change the wrong thing. Plain logic, also run by
// `npm --prefix ui test`.
import { isQuestion, parsePrompt, refusal, sameDevice, waitingPrompt, type Prompt } from "./cli.ts";
import { DEVICE_KINDS, groupFits, riskyPart, waitsForKey } from "./commands.ts";

/** When several lines are shown before they are pasted. */
export type PasteConfirm = "always" | "devices" | "never";

/** The lines as they are sent: no line ends around them, no characters that act as keys. */
export function pasteLines(text: string): string[] {
  return (
    text
      .replace(/\r\n?/g, "\n")
      // A tab completes words on a device; there it is only an indent.
      .replace(/\t/g, " ")
      .replace(/[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/g, "")
      .replace(/^\n+|\n+$/g, "")
      .split("\n")
      .map((line) => line.trimEnd())
  );
}

/** Lines of any configuration: opening it, setting a value, bringing a port up, committing and saving. */
const ORDINARY = /^(system-view|configure|conf(igure)?\s+t(erminal)?|edit\s|config\s|set\s|commit\b|write\s+mem(ory)?$|copy\s+run\S*\s+start\S*$|(no|undo)\s+shut(down)?$)/i;

/** The lines that can stop or delete something. A warning on every configuration would not be read. */
export function riskyLines(lines: string[]): string[] {
  return lines.map((line) => line.trim()).filter((line) => !ORDINARY.test(line) && riskyPart(line) !== null);
}

const DEVICE_SERVERS = ["huawei", "juniper", "cisco", "fortigate", "paloalto"].flatMap((id) => DEVICE_KINDS.find((k) => k.id === id)?.words ?? []);

/** A switch, router or firewall, by its prompt or by how its SSH server names itself. */
export function isDevice(cursorLine: string, serverId: string): boolean {
  const prompt = parsePrompt(cursorLine);
  if (prompt) return prompt.shape !== "shell";
  return groupFits(DEVICE_SERVERS, serverId.replace(/^SSH-[\d.]+-/, "")) || /comware|vrp|cisco|huawei/i.test(serverId);
}

interface PasteWhere {
  confirm: PasteConfirm;
  device: boolean;
  /** The shell takes a paste as one text (bracketed paste) and runs nothing by itself. */
  shell: boolean;
  /** An editor or another program with a screen of its own. */
  fullScreen: boolean;
}

/** `one` = one line for a device, without the line end that would run it. */
export function pastePlan(text: string, where: PasteWhere): "paste" | "ask" | "one" {
  if (where.confirm === "never" || where.fullScreen) return "paste";
  const lines = pasteLines(text);
  if (lines.length === 1) return where.device && /[\r\n]/.test(text) ? "one" : "paste";
  return where.confirm === "devices" && where.shell && !where.device ? "paste" : "ask";
}

/** Numbers of lines with typographic quotes, dashes or invisible spaces, which devices do not know. */
export function oddCharacters(lines: string[]): number[] {
  return lines.flatMap((line, at) => (/[\u00a0\u00ad\u2000-\u200f\u2010-\u201f\u2026\u2028-\u202f\u2060\u3000\ufeff]/.test(line) ? [at + 1] : []));
}

/** Why a paste stands still. */
export type HoldKind = "refused" | "question" | "pager" | "help" | "stranger" | "key" | "closed";

export interface PasteState {
  lines: string[];
  /** Lines sent and answered with a prompt. */
  done: number;
  /** `waiting` = for the answer to line `done`; `held` = the person decides. */
  phase: "waiting" | "held" | "done";
  /** When the last line was sent. */
  sentAt: number;
  hold: { kind: HoldKind; line: number; sent: boolean; text: string } | null;
}

export interface PasteView {
  /** The line of the cursor, up to the cursor. */
  cursor: string;
  /** The cursor is on a later line than the one that was typed on. */
  below: boolean;
  /** From the line that was typed on to the one above the cursor. */
  lines: string[];
}

export interface PasteIo {
  /** Type the line and Enter; from here on `view` tells what came after it. */
  send(line: string): void;
  view(): PasteView;
}

/** Quiet time after which a prompt counts as the end of the answer. */
const SAME_PROMPT_MS = 60;
/** The same for a prompt that looks different than before. */
const NEW_PROMPT_MS = 200;
const PAGER_MS = 200;
/** For everything that would stop the paste or is not certain. */
const UNSURE_MS = 1500;

/** A warning, not a line that was refused: it can be the normal answer on every port. */
const isSoft = (text: string) => !/invalid|incomplete|ambiguous|unrecogni[sz]ed|unknown|error|fail|reject|bad|not /i.test(text) && /^%|^warning/i.test(text);
/** Port names and numbers differ from line to line. */
const softKey = (text: string) => text.replace(/\S*\d\S*/g, "#");

export class LinePaste {
  private state: PasteState;
  private device: Prompt | null = null;
  private accepted = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private ended = false;
  private readonly io: PasteIo;
  private readonly onState: (state: PasteState) => void;

  constructor(lines: string[], io: PasteIo, onState: (state: PasteState) => void) {
    this.io = io;
    this.onState = onState;
    this.state = { lines, done: 0, phase: "waiting", sentAt: 0, hold: null };
  }

  /** False, and nothing is sent, unless an empty prompt waits. */
  start(): boolean {
    this.device = waitingPrompt(this.io.view().cursor);
    if (!this.device) return false;
    this.next();
    return true;
  }

  /** Something was written to the terminal. */
  parsed() {
    if (!this.ended && this.state.phase === "waiting") this.plan();
  }

  /** Stop before the next line. */
  hold(kind: HoldKind, text = "") {
    if (this.ended || this.state.phase !== "waiting") return;
    this.set({ phase: "held", hold: { kind, line: this.state.done, sent: true, text } });
  }

  /** Go on after the line it stopped at. False while no empty prompt of the device waits. */
  resume(): boolean {
    if (this.ended || this.state.phase !== "held") return false;
    const prompt = waitingPrompt(this.io.view().cursor);
    if (!prompt || !this.device || !sameDevice(this.device, prompt)) return false;
    this.device = prompt;
    const { hold } = this.state;
    if (hold?.kind === "refused") for (const line of hold.text.split("\n")) if (isSoft(line.trim())) this.accepted.add(softKey(line.trim()));
    this.advance();
    return true;
  }

  /** Send the next line although no prompt came back, for texts of several lines like a banner. */
  force(): boolean {
    if (this.ended || this.state.phase !== "waiting") return false;
    this.advance();
    return true;
  }

  end() {
    this.ended = true;
    clearTimeout(this.timer);
  }

  private set(patch: Partial<PasteState>) {
    clearTimeout(this.timer);
    this.state = { ...this.state, ...patch };
    this.onState(this.state);
  }

  private advance() {
    this.state = { ...this.state, done: this.state.done + 1, hold: null };
    this.next();
  }

  private next() {
    const { lines, done } = this.state;
    const line = lines[done];
    if (line === undefined) return this.set({ phase: "done", hold: null });
    if (line.includes("?") && this.device?.mode !== "shell") return this.set({ phase: "held", hold: { kind: "help", line: done, sent: false, text: "" } });
    this.set({ phase: "waiting", hold: null, sentAt: Date.now() });
    this.io.send(line);
  }

  /** What the screen means if nothing follows for a while. */
  private plan() {
    clearTimeout(this.timer);
    const view = this.io.view();
    if (!view.below) return;
    const line = this.state.lines[this.state.done] ?? "";
    const answer = view.lines.slice(1);
    const shown = answer.join("\n").trimEnd();
    const after = (ms: number, act: () => void) => (this.timer = setTimeout(act, ms));
    if (waitsForKey(view.cursor, false)) return void after(PAGER_MS, () => this.hold("pager", shown));
    const prompt = waitingPrompt(view.cursor);
    if (!prompt) {
      if (isQuestion(view.cursor)) after(UNSURE_MS, () => this.hold("question", `${shown}\n${view.cursor.trim()}`.trim()));
      return;
    }
    const same = !!this.device && sameDevice(this.device, prompt);
    if (!same && !this.renamedTo(prompt)) return void after(UNSURE_MS, () => this.hold("stranger", view.cursor.trim()));
    // A log message draws the prompt again before the line has even arrived.
    const echoed = !line.trim() || view.lines.some((l) => !!parsePrompt(l)?.rest);
    const unchanged = same && this.device?.name === prompt.name && this.device.mode === prompt.mode;
    after(!echoed ? UNSURE_MS : unchanged ? SAME_PROMPT_MS : NEW_PROMPT_MS, () => {
      this.device = prompt;
      if (refusal(answer.filter((l) => !this.accepted.has(softKey(l.trim()))))) this.hold("refused", shown);
      else this.advance();
    });
  }

  /** `hostname x` was among the lines, and `x` is what the prompt says now. */
  private renamedTo(prompt: Prompt): boolean {
    const name = prompt.name.toLowerCase();
    return this.state.lines.slice(0, this.state.done + 1).some((l) => /\b(hostname|sysname|host-name)\b/i.test(l) && l.toLowerCase().split(/[\s"']+/).includes(name));
  }
}
