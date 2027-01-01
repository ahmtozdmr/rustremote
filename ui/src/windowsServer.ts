// Services and events of a Windows server: what needs a look, and what is asked
// before something is stopped. Plain logic, also run by `npm --prefix ui test`.

export interface WindowsService {
  /** Short name (`W32Time`). */
  name: string;
  /** Name for people, in the language of the server. */
  title: string;
  state: "stopped" | "starting" | "stopping" | "running" | "paused";
  pid: number;
  /** Win32 error of the last run; 0 is none, 1077 "not started since boot". */
  exit_code: number;
}

export interface ServiceStart {
  name: string;
  /** Null: Windows does not say. */
  start: "automatic" | "delayed" | "manual" | "disabled" | null;
  /** An event starts it, so it may rest until then. */
  triggered: boolean;
  /** Came with Windows, as far as the place of its program tells. */
  system: boolean;
}

export interface ServiceDetail {
  account: string;
  program: string;
  description: string;
  /** Running services that need this one. */
  dependents: { name: string; title: string }[];
}

export type ServiceAction = "start" | "stop" | "restart";

/** Which ports of the server answer. */
export interface ServerPorts {
  smb: boolean;
  rpc: boolean;
}

export type EventLevel = "critical" | "error" | "warning" | "information";

export interface EventQuery {
  log: "system" | "application";
  /** Only events that are at least this bad. */
  least: EventLevel;
  /** Null: all there are. */
  hours: number | null;
}

export interface ServerEvent {
  /** As Windows writes it, in UTC. */
  time: string;
  level: EventLevel;
  source: string;
  id: number;
}

export interface EventPage {
  events: ServerEvent[];
  more: boolean;
  /** The texts are those of this computer. */
  oldWay: boolean;
}

export type ServiceView = "all" | "attention" | "running" | "stopped";
export type Starts = ReadonlyMap<string, ServiceStart>;

/** Starts with Windows, does not run, and nothing says that it only waits. */
export function needsLook(service: WindowsService, starts: Starts): boolean {
  const start = starts.get(service.name);
  return service.state === "stopped" && (start?.start === "automatic" || start?.start === "delayed") && !start.triggered;
}

/** By name only: a list that sorts itself anew moves the buttons under the pointer. */
export function sortServices(list: WindowsService[]): WindowsService[] {
  const names = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  return [...list].sort((a, b) => names.compare(a.title, b.title) || names.compare(a.name, b.name));
}

const wordsOf = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean);

export function filterServices(list: WindowsService[], view: ServiceView, query: string, starts: Starts): WindowsService[] {
  const words = wordsOf(query);
  return list.filter((service) => {
    if (view === "attention" && !needsLook(service, starts)) return false;
    if (view === "running" && service.state === "stopped") return false;
    if (view === "stopped" && service.state !== "stopped") return false;
    const text = `${service.title} ${service.name}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** What was installed on the server, and what came with Windows. A service that was not asked yet is in neither. */
export function splitServices(list: WindowsService[], starts: Starts): { installed: WindowsService[]; system: WindowsService[] } {
  const known = list.filter(({ name }) => starts.has(name));
  return { installed: known.filter(({ name }) => !starts.get(name)?.system), system: known.filter(({ name }) => starts.get(name)?.system) };
}

/** Names whose start type is still to be asked, those that do not run first: there it matters. */
export function startsToAsk(list: WindowsService[], starts: Starts): string[] {
  const open = list.filter(({ name }) => !starts.has(name));
  return [...open.filter((s) => s.state === "stopped"), ...open.filter((s) => s.state !== "stopped")].map((s) => s.name);
}

const REMOTE = new Set(["termservice", "lanmanserver", "lanmanworkstation", "rpcss", "rpceptmapper", "dcomlaunch", "samss", "netlogon", "mpssvc", "bfe", "dhcp", "dnscache", "nlasvc", "nsi", "ntds", "kdc", "dns", "adws", "clussvc", "eventlog"]);

/** Without it the server, or signing in to it, may be out of reach. */
export const isNeededForAccess = (name: string) => REMOTE.has(name.toLowerCase());

type Translate = (key: string, values?: Record<string, string | number>) => string;

/** The question before a service is stopped or restarted, or started. */
export function questionText(action: ServiceAction, service: WindowsService, dependents: ServiceDetail["dependents"], at: { host: string; address: string }, t: Translate): string {
  const parts = [t(`winsrv.confirm.${action}`, { name: service.title, ...at })];
  if (action === "start") return parts[0];
  if (dependents.length > 0) parts.push(t(`winsrv.confirm.dependents_${action}`, { list: dependents.map((d) => `• ${d.title}`).join("\n") }));
  // One of the others may be the one that matters.
  if ([service, ...dependents].some(({ name }) => isNeededForAccess(name))) parts.push(t("winsrv.confirm.access"));
  return parts.join("\n\n");
}

/** Every word has to be in the source, the number or the text. */
export function filterEvents<T extends ServerEvent>(list: T[], query: string, textOf: (event: T) => string | null | undefined): T[] {
  const words = wordsOf(query);
  if (words.length === 0) return list;
  return list.filter((event) => {
    const text = `${event.source} ${event.id} ${textOf(event) ?? ""}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}
