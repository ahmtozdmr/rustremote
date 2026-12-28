import { ask } from "@tauri-apps/plugin-dialog";
import { t } from "./i18n";
import { transfers, type TransferKind } from "./transfers";

/** What the user is about to do to the tab. */
export type StopReason = "tab" | "reconnect" | "quit";

/** Longest wait for partial files to be deleted before the tab closes anyway. */
const CLEANUP_MS = 10_000;

const MESSAGES: Record<StopReason, Partial<Record<TransferKind, string>>> = {
  tab: { sftp: "transfer.sftp_tab", rdp: "transfer.rdp_close", smb: "transfer.smb_quit" },
  // SFTP transfers go on over the new connection.
  reconnect: { rdp: "transfer.rdp_reconnect" },
  quit: { sftp: "transfer.sftp_quit", rdp: "transfer.rdp_close", smb: "transfer.smb_quit" },
};

let asking = false;

/** Kinds of transfer that this would cut off. */
const cutOff = (tabs: string[], reason: StopReason) => transfers.kinds(tabs).filter((kind) => MESSAGES[reason][kind]);

/** Whether an action on these tabs would cut a file transfer off. */
export const hasTransfers = (tabs: string[], reason: StopReason): boolean => cutOff(tabs, reason).length > 0;

/**
 * Ask before cutting transfers off, then cancel them cleanly. Resolves to
 * false when the user wants to keep them. Without transfers nothing is asked.
 */
export async function mayStop(tabs: string[], reason: StopReason): Promise<boolean> {
  const kinds = cutOff(tabs, reason);
  if (kinds.length === 0) return true;
  if (asking) return false;
  asking = true;
  try {
    const ok = await ask(kinds.map((kind) => t(MESSAGES[reason][kind]!)).join("\n\n"), {
      title: "RustRemote",
      kind: "warning",
      okLabel: t(reason === "reconnect" ? "transfer.reconnect_anyway" : "transfer.close_anyway"),
      cancelLabel: t("common.cancel"),
    });
    if (ok) await Promise.all(kinds.map((kind) => transfers.cancel(tabs, CLEANUP_MS, kind)));
    return ok;
  } finally {
    asking = false;
  }
}
