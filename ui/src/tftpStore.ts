// The temporary file server. Outside its window, so it stays open while that is closed.
import { useSyncExternalStore } from "react";
import { api, type TftpServer } from "./api";
import { addEvent, NO_ACTIVITY, type Activity } from "./tftp";

export interface FileServer extends TftpServer, Activity {
  folder: string;
  /** `closing`: only what runs is finished. */
  state: "open" | "closing" | "closed";
}

let server: FileServer | null = null;
/** Events of a server that was replaced belong to nobody. */
let turn = 0;
const listeners = new Set<() => void>();

function set(next: FileServer | null) {
  server = next;
  for (const listener of listeners) listener();
}

export const useFileServer = (): FileServer | null =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => server,
  );

export const fileServerOpen = (): boolean => !!server && server.state !== "closed";
export const fileServerSending = (): boolean => fileServerOpen() && server!.transfers.some((transfer) => !transfer.end);

export async function openFileServer(folder: string, device: string, minutes: number) {
  const own = ++turn;
  let activity: Activity = NO_ACTIVITY;
  let state: FileServer["state"] = "open";
  let known = false;
  // The first request can come before the answer to the call.
  const info = await api.tftpStart(folder, device, minutes, (event) => {
    if (own !== turn) return;
    activity = addEvent(activity, event);
    if (event.type === "closing" || event.type === "closed") state = event.type;
    if (known && server) set({ ...server, ...activity, state });
  });
  known = true;
  if (own === turn) set({ ...info, folder, ...activity, state });
}

export function closeFileServer(now: boolean) {
  if (!fileServerOpen()) return;
  void api.tftpStop(now).catch(() => undefined);
}

/** Forget a closed server. */
export function clearFileServer() {
  if (!fileServerOpen()) set(null);
}
