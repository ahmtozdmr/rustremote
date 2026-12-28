// Which tab a click on a saved host leads to. Plain logic, also run by `npm --prefix ui test`.
import type { Protocol, Target } from "./api";

interface OpenTab {
  key: string;
  target: Target;
  protocol: Protocol;
  status: "connecting" | "connected" | "closed" | "error";
  /** The host's settings were changed after the tab opened. */
  stale: boolean;
}

export type OpenAction = { kind: "new" } | { kind: "focus" | "reconnect"; key: string };

/**
 * One tab per saved host: an open one is shown again, a dropped one connects
 * again in place. `another` asks for a second tab, which only SSH allows.
 */
export function openAction(tabs: OpenTab[], node: { id: string; protocol: Protocol }, another = false): OpenAction {
  if (another && node.protocol === "ssh") return { kind: "new" };
  const own = tabs.filter((tab) => tab.target.kind === "node" && !tab.target.management && !tab.target.docker && tab.target.id === node.id && tab.protocol === node.protocol);
  const live = own.find((tab) => tab.status === "connecting" || tab.status === "connected");
  const tab = live ?? own.at(-1);
  if (!tab) return { kind: "new" };
  // A web page keeps its old login and certificate setting until it is opened again;
  // running terminals and desktops are never cut off by a click.
  const reopen = !live || (tab.protocol === "web" && tab.stale);
  return { kind: reopen ? "reconnect" : "focus", key: tab.key };
}
