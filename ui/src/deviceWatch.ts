// What is still open on a device: a change it will take back by itself, and
// changes that are not saved or not committed. Read from the terminal only, from
// the commands behind the prompt and what the device answers. A countdown is
// "confirmed" only when the device says so; everything less is shown as such.
// Plain logic, also run by `npm --prefix ui test`.
import { parsePrompt, refusal, sameDevice, waitingPrompt, type Prompt } from "./cli.ts";

export const MINUTE_MS = 60_000;

/** Whose way of taking changes back it is. */
export type RollbackKind = "junos" | "huawei" | "cisco" | "fortigate";

export interface Rollback {
  device: string;
  kind: RollbackKind;
  /** When the device goes back (ms since the epoch). */
  until: number;
  /** Counted from the command, because the device did not tell the time. */
  approx: boolean;
  /**
   * `sent` = a confirmation went out and was not refused, but the device did not
   * say that it counts. `reverted` = the device says that it goes back.
   * `over` = nothing waits any more, but not known whether it was kept.
   */
  state: "running" | "sent" | "confirmed" | "reverted" | "over";
}

export interface Unsaved {
  device: string;
  /** `cfg_save` = a FortiGate that no longer saves by itself. */
  kind: "save" | "commit" | "cfg_save";
  command: string;
  /** Saving was tried and the device did not say that it worked. */
  tried: boolean;
}

export interface WatchState {
  rollback: Rollback | null;
  unsaved: Unsaved | null;
}

/** Commands that only show a rollback that is running; nothing is changed by them. */
export const STATUS_COMMANDS: Partial<Record<RollbackKind, string>> = {
  junos: "show system commit",
  huawei: "display configuration trial status",
  cisco: "show archive config rollback timer",
};

interface Device {
  prompt: Prompt;
  rollback: Rollback | null;
  unsaved: Unsaved | null;
  /** FortiGate: what `cfg-save` is set to, and what was typed but not ended with `end` yet. */
  cfgSave: "revert" | "manual" | null;
  cfgTimeout: number;
  typed: { save?: string; timeout?: number };
  changed: boolean;
}

interface Command {
  device: Device;
  prompt: Prompt;
  text: string;
  at: number;
  answer: string[];
  /** The device said that it saved or committed. */
  proof: boolean;
}

/** What a watch knows, for the terminal that goes on in another window. */
export interface SavedWatch {
  devices: Device[];
  /** `device` = its place in the list. */
  command: (Omit<Command, "device"> & { device: number }) | null;
  /** Open when the rest was lost, until the device is seen again. */
  kept: WatchState;
}

/** Long outputs belong to `show`; what matters stands at their start. */
const MAX_ANSWER = 200;
/** Lines without any of these words need no closer look. */
const TELLING = /commit|roll|trial|confirm|sav|cop|ok\]|complete|success/i;

const READ_ONLY = /^(do(-exec)?\s|show\b|sh\s|display\b|dis\s|exit$|end$|quit$|q$|return$|top$|up\b|ping\b|tracer|help\b|run\s|get\b|diag|execute\b|exec?\s|edit$|[!#?])/i;
const CISCO_SAVE = /^(do\s+)?(wr(i(te?)?)?(\s+mem\w*)?|copy\s+r\S*\s+s\S*)$/i;
const HUAWEI_SAVE = /^sav?e?(\s|$)/i;
const SAVED = /^\[ok\]|copy complete|copied successfully|completed successfully|\bsaved?\b.*\bsuccess/i;
const COMMITTED = /\bcommit complete$|configuration committed successfully/i;
const JUNOS_CHANGE = /^(set|delete|rename|insert|copy|move|load|rollback|activate|deactivate|annotate|replace|protect|unprotect|wildcard)\b/i;
/** `commit`, `commit and-quit`, `commit comment "x"`, but not the kinds that do not confirm. */
const isPlainCommit = (text: string) => /^commit\b/i.test(text) && !/\b(confirmed|check|trial|at|prepare|abort)\b/i.test(text.replace(/"[^"]*"/g, ""));

const REVERT_TIMER = /^conf\S*\s+t\S*\s.*\brev\S*\s+ti\S*\s+(idle\s+)?(\d+)/i;

export class DeviceWatch {
  private devices: Device[] = [];
  private command: Command | null = null;
  private kept: WatchState = { rollback: null, unsaved: null };

  saved(): SavedWatch {
    const { command, devices, kept } = this;
    return { devices, command: command && { ...command, device: devices.indexOf(command.device) }, kept };
  }

  load(saved: SavedWatch | null) {
    if (!saved) return;
    const { devices, command, kept } = structuredClone(saved);
    this.devices = devices;
    const device = command && devices[command.device];
    this.command = command && device ? { ...command, device } : null;
    this.kept = kept;
  }

  /** The line of the cursor after something was written: only here a new prompt is believed. */
  cursor(line: string, now: number) {
    const prompt = waitingPrompt(line);
    if (!prompt || prompt.shape === "shell") return;
    const known = this.find(prompt);
    if (known) this.arrived(known, prompt);
    else {
      const own = <T extends { device: string }>(matter: T | null) => (matter && sameDevice({ ...prompt, name: matter.device }, prompt) ? matter : null);
      const rollback = own(this.kept.rollback);
      const unsaved = own(this.kept.unsaved);
      this.kept = { rollback: rollback ? null : this.kept.rollback, unsaved: unsaved ? null : this.kept.unsaved };
      this.devices.push({ prompt, rollback, unsaved, cfgSave: null, cfgTimeout: 600_000, typed: {}, changed: false });
    }
    this.finish(now);
  }

  /** A line that is complete, wrapped rows joined. */
  line(text: string, now: number) {
    // Servers can write a lot; their lines are of no interest.
    if (this.devices.length === 0) return;
    const prompt = this.devices.some((d) => text.includes(d.prompt.name.replace(/-.*$/, ""))) ? parsePrompt(text) : null;
    const device = prompt && this.find(prompt);
    if (prompt && device) {
      this.finish(now);
      this.arrived(device, prompt);
      if (prompt.rest) this.command = { device, prompt, text: prompt.rest, at: now, answer: [], proof: false };
      return;
    }
    if (this.command && this.command.answer.length < MAX_ANSWER) this.command.answer.push(text);
    if (TELLING.test(text)) this.read(text.trim(), now);
  }

  /** The most urgent of all devices reached in this terminal. */
  state(): WatchState {
    const rank = (r: Rollback) => (r.state === "running" || r.state === "sent" ? 0 : 1);
    const rollbacks = [...this.devices, this.kept].flatMap((d) => d.rollback ?? []).sort((a, b) => rank(a) - rank(b) || a.until - b.until);
    return { rollback: rollbacks[0] ?? null, unsaved: this.devices.find((d) => d.unsaved)?.unsaved ?? this.kept.unsaved };
  }

  dismiss(name: string) {
    for (const device of this.devices) if (device.rollback?.device === name) device.rollback = null;
    if (this.kept.rollback?.device === name) this.kept = { ...this.kept, rollback: null };
  }

  private find(prompt: Prompt): Device | undefined {
    return this.devices.find((d) => sameDevice(d.prompt, prompt));
  }

  /** Huawei shows in the prompt whether changes wait for a commit. */
  private arrived(device: Device, prompt: Prompt) {
    if (prompt.mode === "uncommitted") device.unsaved = { device: device.prompt.name, kind: "commit", command: "commit", tried: false };
    else if (device.unsaved?.kind === "commit" && prompt.shape === "square") device.unsaved = { ...device.unsaved, kind: "save", command: "save" };
  }

  private begin(device: Device, kind: RollbackKind, until: number, approx: boolean) {
    device.rollback = { device: device.prompt.name, kind, until, approx, state: "running" };
  }

  /** What the device writes, as an answer or at any moment. */
  private read(text: string, now: number) {
    const command = this.command;
    const device = command?.device ?? this.devices.at(-1);
    if (!device) return;
    const open = device.rollback;
    let m = /commit confirmed(?: will be (?:automatically )?rolled back|, rollback) in (\d+) ?min/i.exec(text);
    if (m) {
      const until = now + Number(m[1]) * MINUTE_MS;
      // Later reminders are rounded; only a clear difference is a new time.
      if (!open || open.state === "reverted" || /^commit confirmed/i.test(command?.text ?? "") || Math.abs(open.until - until) > 1.5 * MINUTE_MS) this.begin(device, "junos", until, false);
      return;
    }
    if (/commit was not confirmed; automatic rollback complete/i.test(text) || /ROLLBK_CNFMD_CHG_ROLLBACK_START/.test(text)) {
      if (open) device.rollback = { ...open, state: "reverted" };
      return;
    }
    m = /not confirmed in (\d+) seconds/i.exec(text) ?? /^Trial time left \(sec\):\s*(\d+)/i.exec(text);
    if (m) return this.begin(device, "huawei", now + Number(m[1]) * 1000, false);
    if (/^Trial status:\s*INACTIVE/i.test(text) || /No Rollback Confirmed Change pending/i.test(text)) {
      if (open) device.rollback = { ...open, state: open.state === "sent" && now < open.until ? "confirmed" : open.state === "running" || open.state === "sent" ? "over" : open.state };
      return;
    }
    m = /Scheduled to rollback to config .* in (\d+) minutes?/i.exec(text);
    if (m) return this.begin(device, "cisco", now + Number(m[1]) * MINUTE_MS, false);
    if (command && /^Rollback Confirmed Change: Backing up/i.test(text)) {
      const timer = REVERT_TIMER.exec(command.text);
      if (timer) this.begin(device, "cisco", now + Number(timer[2]) * MINUTE_MS, !!timer[1]);
      return;
    }
    if (!command) return;
    if (COMMITTED.test(text)) {
      command.proof = true;
      if (device.unsaved?.kind === "commit") device.unsaved = null;
      if (open && open.kind === "junos" && isPlainCommit(command.text)) device.rollback = { ...open, state: "confirmed" };
    } else if (SAVED.test(text) && (CISCO_SAVE.test(command.text) || HUAWEI_SAVE.test(command.text))) {
      command.proof = true;
      if (device.unsaved?.kind === "save") device.unsaved = null;
    }
  }

  /** The prompt is back: what the last command has done. */
  private finish(now: number) {
    const command = this.command;
    if (!command) return;
    this.command = null;
    const { device, prompt, text, answer, proof } = command;
    if (CISCO_SAVE.test(text) || (prompt.shape !== "plain" && HUAWEI_SAVE.test(text))) {
      if (!proof && device.unsaved?.kind === "save") device.unsaved = { ...device.unsaved, tried: true };
      return;
    }
    if (refusal(answer.filter((l) => !/^\s*(%|warning:)\s*warning|^\s*warning\b/i.test(l)))) return;
    if (this.confirmed(command, now)) return;
    if (prompt.shape === "forti") return this.fortigate(command, now);
    if ((prompt.mode !== "config" && prompt.mode !== "uncommitted") || READ_ONLY.test(text)) return;
    const name = device.prompt.name;
    if (prompt.shape === "plain") device.unsaved = { device: name, kind: "save", command: "write memory", tried: false };
    else if (prompt.shape === "square" && device.unsaved?.kind !== "commit" && !/^(commit|abort)\b/i.test(text)) device.unsaved = { device: name, kind: "save", command: "save", tried: false };
    else if (prompt.shape === "user" && JUNOS_CHANGE.test(text)) device.unsaved = { device: name, kind: "commit", command: "commit", tried: false };
  }

  /** Commands that start a countdown or confirm it. */
  private confirmed({ device, prompt, text, answer, proof, at }: Command, now: number): boolean {
    const open = device.rollback;
    const waits = open?.state === "running" || open?.state === "sent";
    const sent = () => {
      if (open && waits) device.rollback = { ...open, state: "sent" };
      return true;
    };
    if (/^commit\b/i.test(text)) {
      const trial = /^commit\s+trial(?:\s+(\d+))?/i.exec(text);
      if (trial) {
        if (!open || !waits || open.until < at) this.begin(device, "huawei", now + Number(trial[1] ?? 600) * 1000, true);
        return true;
      }
      const minutes = /\bconfirmed(?:\s+(\d+))?/i.exec(text.replace(/"[^"]*"/g, ""));
      if (minutes) {
        if (proof && (!open || !waits)) this.begin(device, "junos", now + Number(minutes[1] ?? 10) * MINUTE_MS, true);
        return true;
      }
      if (/\bcheck\b/i.test(text)) return answer.some((l) => /check succeeds/i.test(l)) ? sent() : true;
      return open?.kind === "huawei" && prompt.shape === "square" ? sent() : true;
    }
    if (/^abort\s+trial\b/i.test(text)) {
      if (open) device.rollback = { ...open, state: "reverted" };
      return true;
    }
    if (/^(do\s+)?conf\S*\s+confirm$/i.test(text)) return sent();
    const again = /^(?:do\s+)?conf\S*\s+rev\S*\s+ti\S*\s+(idle\s+)?(\d+)/i.exec(text);
    if (again && open) this.begin(device, "cisco", now + Number(again[2]) * MINUTE_MS, !!again[1]);
    return !!again || REVERT_TIMER.test(text);
  }

  private fortigate({ device, prompt, text }: Command, now: number) {
    if (/^exec?\S*\s+cfg\s+save$/i.test(text)) {
      if (device.rollback) device.rollback = { ...device.rollback, state: "sent" };
      return;
    }
    if (prompt.mode !== "config") return;
    const save = /^set\s+cfg-save\s+(revert|manual|automatic)/i.exec(text);
    if (save) device.typed.save = save[1]!.toLowerCase();
    const timeout = /^set\s+cfg-revert-timeout\s+(\d+)/i.exec(text);
    if (timeout) device.typed.timeout = Number(timeout[1]) * 1000;
    if (/^(set|unset|delete|move|append|purge|rename|clone)\b/i.test(text)) device.changed = true;
    if (!/^end$/i.test(text) || !device.changed) return;
    device.changed = false;
    device.cfgTimeout = device.typed.timeout ?? device.cfgTimeout;
    if (device.typed.save) device.cfgSave = device.typed.save === "automatic" ? null : (device.typed.save as "revert" | "manual");
    const ended = device.typed.save === "automatic";
    device.typed = {};
    const name = device.prompt.name;
    device.unsaved = device.cfgSave ? { device: name, kind: "cfg_save", command: "set cfg-save automatic", tried: false } : null;
    if (ended && device.rollback?.state === "sent") device.rollback = null;
    // Sources differ on what starts the clock; the first change is the earliest it can be.
    if (device.cfgSave === "revert" && device.rollback?.state !== "running") this.begin(device, "fortigate", now + device.cfgTimeout, true);
  }
}

export type ConfirmStep = { command: string } | { need: "device" | "prompt" | "config" | "exec" };

/** The command that keeps the changes, for the prompt that waits now, or what is missing. */
export function confirmStep(rollback: Rollback, cursorLine: string): ConfirmStep {
  const prompt = waitingPrompt(cursorLine);
  if (!prompt) return { need: "prompt" };
  const own: Prompt = { ...prompt, name: rollback.device };
  if (!sameDevice(own, prompt)) return { need: "device" };
  switch (rollback.kind) {
    case "junos":
      return prompt.mode === "config" ? { command: "commit" } : { need: "config" };
    case "huawei":
      return prompt.shape === "square" ? { command: "commit" } : { need: "config" };
    case "cisco":
      return { command: prompt.mode === "config" ? "do configure confirm" : "configure confirm" };
    case "fortigate":
      return prompt.mode === "exec" || /\(global\)/.test(cursorLine) ? { command: "execute cfg save" } : { need: "exec" };
  }
}

/** Text of the dictionary about changes that are not final. */
export const unsavedKey = (u: Unsaved) => `unsaved.${u.kind}${u.tried ? "_tried" : ""}`;

/** What would be left open, as texts of the dictionary, if the terminal were closed now. */
export function openMatters({ rollback, unsaved }: WatchState, warnUnsaved: boolean, now: number): { key: string; device: string; minutes: number; command: string }[] {
  const found: ReturnType<typeof openMatters> = [];
  if (rollback && (rollback.state === "running" || rollback.state === "sent") && rollback.until > now) {
    found.push({ key: rollback.state === "sent" ? "rollback.close_sent" : "rollback.close", device: rollback.device, minutes: Math.ceil((rollback.until - now) / MINUTE_MS), command: "" });
  }
  if (unsaved && warnUnsaved) found.push({ key: unsavedKey(unsaved), device: unsaved.device, minutes: 0, command: unsaved.command });
  return found;
}
