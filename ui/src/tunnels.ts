// Port forwarding ("tunnels"): what needs no window. Plain logic, also run by `npm --prefix ui test`.
import type { Tunnel } from "./api";

/** Tunnels listen here only, so that nobody else in the network can use them. */
const LOCALHOST = "127.0.0.1";
/** Above the ports that programs and Windows use for themselves, and easy to recognise: 5432 becomes 15432. */
const OFFSET = 10_000;
const PORT_MAX = 65_535;

const withPort = (host: string, port: number) => (host.includes(":") ? `[${host}]:${port}` : `${host}:${port}`);
export const localAddress = (tunnel: Pick<Tunnel, "local_port">): string => `${LOCALHOST}:${tunnel.local_port}`;
export const targetAddress = (tunnel: Pick<Tunnel, "host" | "port">): string => withPort(tunnel.host, tunnel.port);
export const tunnelName = (tunnel: Tunnel): string => tunnel.name || targetAddress(tunnel);

/** A typed port; null = none. */
export function readPort(text: string): number | null {
  const typed = text.trim();
  if (!/^\d{1,5}$/.test(typed)) return null;
  const port = Number(typed);
  return port >= 1 && port <= PORT_MAX ? port : null;
}

/** Port of this computer for `target` that no tunnel of `others` has. */
export function suggestPort(target: number, others: readonly Pick<Tunnel, "local_port">[]): number {
  const taken = new Set(others.map((tunnel) => tunnel.local_port));
  const first = target + OFFSET <= PORT_MAX ? target + OFFSET : target;
  for (let port = first; port <= PORT_MAX; port++) if (!taken.has(port)) return port;
  return first;
}
