// Containers in the Docker window: their order, what is said about them, and the
// hosts Docker was seen on. Plain logic, also run by `npm --prefix ui test`.

/** What a tab shows of a container instead of the shell of its host. */
export interface DockerTab {
  /** Where the password for sudo waits for the first connection. */
  ticket: string | null;
  container: string;
  /** Null shows the log. */
  shell: "bash" | "sh" | null;
  sudo: boolean;
  /** Lines of the log to begin with. */
  lines?: number | null;
  /** The log with the time of every line. */
  times?: boolean;
  /** The log goes on with new lines. */
  live?: boolean | null;
  /** Name of the host, for the group of its tabs. */
  host?: string;
}

/** How a log is shown: chosen when it is opened and kept for the next one. */
export interface LogView {
  lines: number;
  times: boolean;
  live: boolean;
}
const LOG_KEY = "rustremote.docker.log";
export const LOG_LINES = 200;
/** Offered with one click. */
export const LOG_CHOICES = [50, 100, 500, 1000];

/** Whole lines, at least one and no more than the terminal keeps. */
export function logLines(typed: string, most: number): number {
  const lines = /^\s*\d+\s*$/.test(typed) ? Number(typed) : LOG_LINES;
  return Math.min(Math.max(lines, 1), most);
}

export function savedLogView(): LogView {
  try {
    const saved = JSON.parse(localStorage.getItem(LOG_KEY) ?? "null") as Partial<LogView> | null;
    return { lines: Number.isInteger(saved?.lines) && saved!.lines! > 0 ? saved!.lines! : LOG_LINES, times: saved?.times === true, live: saved?.live !== false };
  } catch {
    return { lines: LOG_LINES, times: false, live: true };
  }
}

export function saveLogView(view: LogView) {
  try {
    localStorage.setItem(LOG_KEY, JSON.stringify(view));
  } catch {
    // Then the next window begins with the usual number again.
  }
}

/** Title of a container's tab inside the group of its host, whose name stands there already. */
export function titleInGroup(title: string, host: string | undefined): string {
  const end = ` · ${host}`;
  return host && title.endsWith(end) ? title.slice(0, -end.length) : title;
}

export type SpanUnit = "second" | "minute" | "hour" | "day" | "week" | "month" | "year";

export interface Container {
  /** Full id: a container made anew under the same name has another one. */
  id: string;
  name: string;
  image: string;
  /** Status in the words of Docker. */
  text: string;
  state: "running" | "paused" | "restarting" | "exited" | "created" | "dead" | "other";
  health: "healthy" | "unhealthy" | "starting" | null;
  code: number | null;
  /** How long it has been running, or how long ago it ended. */
  span: [number, SpanUnit] | null;
}

/** `bad`: does not do its work. `off`: ended in order, or was never started. */
export type Mood = "good" | "bad" | "wait" | "off";

export function moodOf({ state, health, code }: Container): Mood {
  if (state === "restarting" || state === "dead" || health === "unhealthy") return "bad";
  if (state === "running") return health === "starting" ? "wait" : "good";
  if (state === "exited") return code ? "bad" : "off";
  return state === "created" ? "off" : "wait";
}

const MOODS: Mood[] = ["bad", "wait", "off", "good"];

/** What needs a look comes first, then by name; `anpr-2` before `anpr-10`. */
export function sortContainers(list: Container[]): Container[] {
  const names = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
  return [...list].sort((a, b) => MOODS.indexOf(moodOf(a)) - MOODS.indexOf(moodOf(b)) || names.compare(a.name, b.name));
}

/** Every word has to be in the name or the image. */
export function filterContainers(list: Container[], query: string): Container[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter(({ name, image }) => words.every((word) => `${name} ${image}`.toLowerCase().includes(word)));
}

/** Whether it has processes, so that there is a shell and a restart instead of a start. */
export const isUp = ({ state }: Container) => state === "running" || state === "paused" || state === "restarting";
/** A shell needs a container that really runs. */
export const hasShell = ({ state }: Container) => state === "running";

type Translate = (key: string, values?: Record<string, string | number>) => string;

/** "Running for 3 days, unhealthy", in the language of the app. */
export function statusText(container: Container, t: Translate): string {
  const { state, health, code, span, text } = container;
  if (state === "other") return text;
  // One that restarts all the time ended seconds ago in any case.
  const time = span && state !== "restarting" && t(`docker.unit.${span[1]}`, { n: span[0] });
  const up = isUp(container);
  return [
    t(`docker.state.${state}`),
    ...(time ? [t(up ? "docker.for" : "docker.ago", { time })] : []),
    ...(code ? [t("docker.code", { code })] : []),
    ...(health === "unhealthy" || health === "starting" ? [t(`docker.health.${health}`)] : []),
  ].join(", ");
}

const SEEN_KEY = "rustremote.docker.seen";

/** Hosts Docker was seen on, by id: only there it stands in the menu itself. */
export function dockerHosts(): Set<string> {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "[]");
    return new Set(Array.isArray(list) ? list.filter((id) => typeof id === "string") : []);
  } catch {
    return new Set();
  }
}

export function rememberDocker(id: string) {
  const seen = dockerHosts();
  if (seen.has(id)) return;
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify([...seen, id]));
  } catch {
    // Then it stays under Tools.
  }
}
