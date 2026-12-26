import { ask } from "@tauri-apps/plugin-dialog";
import { t } from "./i18n";
import { transfers, type TransferKind } from "./transfers";

/** What the user is about to do to the tab. */
export type StopReason = "panel" | "tab" | "reconnect" | "quit";

/** Longest wait for partial files to be deleted before the tab closes anyway. */
const CLEANUP_MS = 10_000;

const MESSAGES: Record<StopReason, Record<TransferKind, string>> = {
  panel: { sftp: "transfer.sftp_panel", rdp: "transfer.rdp_close", smb: "transfer.smb_quit" },
  tab: { sftp: "transfer.sftp_tab", rdp: "transfer.rdp_close", smb: "transfer.smb_quit" },
  reconnect: { sftp: "transfer.sftp_reconnect", rdp: "transfer.rdp_reconnect", smb: "transfer.smb_quit" },
  quit: { sftp: "transfer.sftp_quit", rdp: "transfer.rdp_close", smb: "transfer.smb_quit" },
};

let asking = false;

/** Whether an action on these tabs would cut a file transfer off. */
export function hasTransfers(tabs: string[], reason: StopReason): boolean {
  const kinds = transfers.kinds(tabs);
  return reason === "panel" ? kinds.includes("sftp") : kinds.length > 0;
}

/**
 * Ask before cutting transfers off, then cancel them cleanly. Resolves to
 * false when the user wants to keep them. Without transfers nothing is asked.
 */
export async function mayStop(tabs: string[], reason: StopReason): Promise<boolean> {
  if (!hasTransfers(tabs, reason)) return true;
  if (asking) return false;
  asking = true;
  try {
    const kinds = reason === "panel" ? (["sftp"] as const) : transfers.kinds(tabs);
    const ok = await ask(kinds.map((kind) => t(MESSAGES[reason][kind])).join("\n\n"), {
      title: "RustRemote",
      kind: "warning",
      okLabel: t(reason === "reconnect" ? "transfer.reconnect_anyway" : "transfer.close_anyway"),
      cancelLabel: t("common.cancel"),
    });
    if (ok) await transfers.cancel(tabs, CLEANUP_MS, reason === "panel" ? "sftp" : undefined);
    return ok;
  } finally {
    asking = false;
  }
}
