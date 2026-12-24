// Temporary file server: what its events add up to, and the commands for the device.
// Plain logic, also run by `npm --prefix ui test`.
import type { TftpEvent } from "./api";

export interface Transfer {
  id: number;
  file: string;
  size: number;
  sent: number;
  /** Null while it runs. */
  end: { ok: true; ms: number } | { ok: false; reason: "no_answer" | "refused" | "stopped" | "io"; detail: string | null } | null;
}

/** A request that got no file. */
export interface Refusal {
  kind: "stranger" | "write_refused" | "not_found" | "text_mode";
  /** Address or file name. */
  what: string;
  /** How often. */
  n: number;
}

export interface Activity {
  /** The newest first. */
  transfers: Transfer[];
  refusals: Refusal[];
}

export const NO_ACTIVITY: Activity = { transfers: [], refusals: [] };
const KEEP = 50;

function refuse(now: Activity, kind: Refusal["kind"], what: string): Activity {
  const known = now.refusals.find((r) => r.kind === kind && r.what === what);
  const rest = now.refusals.filter((r) => r !== known);
  return { ...now, refusals: [{ kind, what, n: (known?.n ?? 0) + 1 }, ...rest].slice(0, KEEP) };
}

export function addEvent(now: Activity, event: TftpEvent): Activity {
  const change = (id: number, patch: (transfer: Transfer) => Partial<Transfer>) => ({
    ...now,
    transfers: now.transfers.map((transfer) => (transfer.id === id ? { ...transfer, ...patch(transfer) } : transfer)),
  });
  switch (event.type) {
    case "stranger":
      return refuse(now, event.type, event.address);
    case "write_refused":
    case "not_found":
    case "text_mode":
      return refuse(now, event.type, event.file);
    case "started":
      return { ...now, transfers: [{ id: event.id, file: event.file, size: event.size, sent: 0, end: null }, ...now.transfers].slice(0, KEEP) };
    case "progress":
      return change(event.id, () => ({ sent: event.sent }));
    case "finished":
      return change(event.id, (transfer) => ({ sent: transfer.size, end: { ok: true, ms: event.ms } }));
    case "failed":
      return change(event.id, () => ({ end: { ok: false, reason: event.reason, detail: event.detail } }));
    case "closing":
    case "closed":
      return now;
  }
}

/** What to type on the device to fetch a file; from the makers' documents, not tried on all models. */
export function deviceCommands(address: string, file: string): { title: string; command: string }[] {
  return [
    { title: "Cisco", command: `copy tftp://${address}/${file} flash:` },
    { title: "Huawei", command: `tftp ${address} get ${file}` },
    { title: "FortiGate", command: `execute restore image tftp ${file} ${address}` },
    { title: "Palo Alto", command: `tftp import software from ${address} file ${file}` },
  ];
}

/** Names that many devices cannot ask for on their command line. */
export const isAwkward = (file: string): boolean => /[^\x21-\x7e]|["'?|]/.test(file);

export const MINUTES = [15, 30, 60, 120];
