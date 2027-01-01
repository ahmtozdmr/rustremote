// Services and journal of a Linux server: what needs a look, what is hidden, and
// what is asked before something is stopped. Plain logic, also run by `npm --prefix ui test`.
import type { EventLevel, ServiceAction } from "./windowsServer";

export interface LinuxService {
  /** Name without `.service`. */
  name: string;
  title: string;
  state: "running" | "done" | "stopped" | "failed" | "restarting" | "starting" | "stopping";
  start: "automatic" | "manual" | "needed" | "masked" | null;
  /** Comes with the operating system, as far as its name tells. */
  system: boolean;
  /** Stopping it would stop the SSH service. */
  protected: boolean;
  pid: number;
  user: string;
  file: string;
  /** As the server writes it. */
  since: string;
  memory: number | null;
  /** systemd's word and the exit code of the last run. */
  failure: [string, number] | null;
  /** Running services that are stopped with it. */
  dependents: string[];
  /** Sockets, timers and the like that may start it again. */
  triggers: string[];
}

export interface JournalQuery {
  service: string | null;
  least: EventLevel;
  hours: number | null;
  count: number;
}

export interface JournalEntry {
  /** Milliseconds since 1970. */
  time: number;
  level: EventLevel;
  source: string;
  text: string;
}

export type LinuxView = "all" | "attention" | "running" | "stopped";

/** How many entries are read: first, then with each "older". */
export const JOURNAL_STEPS = [200, 1000, 5000];
export const nextStep = (count: number): number | null => JOURNAL_STEPS.find((step) => step > count) ?? null;

export const needsLook = ({ state }: LinuxService) => state === "failed" || state === "restarting";
/** There is something to stop. */
export const isUp = ({ state }: LinuxService) => state !== "stopped" && state !== "failed";

/** By name only: a list that sorts itself anew moves the buttons under the pointer. */
export function sortServices(list: LinuxService[]): LinuxService[] {
  const names = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
  return [...list].sort((a, b) => names.compare(a.name, b.name));
}

const wordsOf = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean);

export function filterServices(list: LinuxService[], view: LinuxView, query: string, withSystem: boolean): LinuxService[] {
  const words = wordsOf(query);
  return list.filter((service) => {
    if (service.system && !withSystem) return false;
    if (view === "attention" && !needsLook(service)) return false;
    if (view === "running" && !isUp(service)) return false;
    if (view === "stopped" && isUp(service)) return false;
    const text = `${service.name} ${service.title}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** Every word has to be in the source or the text. */
export function filterEntries(list: JournalEntry[], query: string): JournalEntry[] {
  const words = wordsOf(query);
  if (words.length === 0) return list;
  return list.filter(({ source, text }) => {
    const all = `${source} ${text}`.toLowerCase();
    return words.every((word) => all.includes(word));
  });
}

const ACCESS = new Set(["network", "networking", "networkmanager", "systemd-networkd", "systemd-resolved", "systemd-logind", "systemd-udevd", "dbus", "dbus-broker", "messagebus", "polkit", "firewalld", "ufw", "nftables", "iptables", "sssd", "nslcd", "winbind", "tailscaled", "zerotier-one", "strongswan", "ipsec", "cloudflared", "teleport"]);

/** Without it the server, or signing in to it, may be out of reach. */
export const isNeededForAccess = (name: string) => ACCESS.has(name.toLowerCase()) || /^(wg-quick@|openvpn|strongswan)/.test(name);

type Translate = (key: string, values?: Record<string, string | number>) => string;

/** The question before a service is stopped, restarted or started. */
export function questionText(action: ServiceAction, service: LinuxService, at: { host: string; address: string }, t: Translate): string {
  const parts = [t(`winsrv.confirm.${action}`, { name: service.name, ...at })];
  if (action === "start") return parts[0];
  const { dependents, triggers } = service;
  if (dependents.length > 0) parts.push(t(`winsrv.confirm.dependents_${action}`, { list: dependents.map((name) => `• ${name}`).join("\n") }));
  if (action === "stop" && triggers.length > 0) parts.push(t("linsrv.confirm.triggers", { list: triggers.join(", ") }));
  if ([service.name, ...dependents].some(isNeededForAccess)) parts.push(t("winsrv.confirm.access"));
  return parts.join("\n\n");
}

/** What the login user lacks: sudo may help, it wants a password, or that was wrong. */
export type SudoNeed = "offer" | "ask" | "wrong";

export function sudoNeed(code: string | null): SudoNeed | null {
  if (code === "svc_denied") return "offer";
  if (code === "sudo_password_needed") return "ask";
  return code === "sudo_wrong_password" ? "wrong" : null;
}

/** "340 MB". */
export function memoryText(bytes: number): string {
  const mb = bytes / 1024 / 1024;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.max(1, Math.round(mb))} MB`;
}
