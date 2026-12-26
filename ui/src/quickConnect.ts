// What was typed into Quick connect. Plain logic, also run by `npm --prefix ui test`.
import type { Protocol } from "./api";

export interface QuickAddress {
  protocol?: Protocol;
  user?: string;
  host: string;
  port?: number;
}

/**
 * Parse `proto://user@host:port` (every part but host optional). The last `@`
 * ends the user name: a domain login has one of its own (`name@firma.local`).
 */
export function parseQuick(raw: string): QuickAddress | null {
  const m = /^(?:(ssh|sftp|rdp|vnc|https?):\/\/)?(?:([^/\s]+)@)?([^@:/\s]+|\[[^\]]+\])(?::(\d{1,5}))?(\/.*)?$/i.exec(raw.trim());
  if (!m) return null;
  const scheme = m[1]?.toLowerCase();
  const protocol = (scheme === "http" || scheme === "https" ? "web" : scheme) as Protocol | undefined;
  return { protocol, user: m[2], host: scheme?.startsWith("http") ? raw.trim() : m[3]!, port: m[4] ? Number(m[4]) : undefined };
}

/** The two fields together: a user name typed in its own field counts, one in the address only without it. */
export function readQuick(address: string, user: string): QuickAddress | null {
  const parsed = parseQuick(address);
  return parsed && { ...parsed, user: user.trim() || parsed.user };
}
