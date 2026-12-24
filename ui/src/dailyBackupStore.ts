// The daily backup of device configurations while the app is open: when it is
// due, the run itself and what the status bar says about it.
import { useSyncExternalStore } from "react";
import { api, type DailyBackup, type DeviceReport, type Tree } from "./api";
import { canRun } from "./bulkRun";
import { knownKinds } from "./configBackup";
import { chosenDevices, dueDevices, inOrder, type DailyDevice, type Marks } from "./dailyBackup";
import { deviceRunStore, type DeviceRow } from "./deviceRunStore";

export type DailyRow = DeviceRow<DeviceReport>;

/** Fewer than by hand: nobody waits for it. */
const PARALLEL = { alone: 3, byHand: 5 };

const store = deviceRunStore<DeviceReport, object>({ state: "skipped", version: null, before: null, added: 0, removed: 0, cut: false, answer: null, error: null, ms: 0 }, api.configDailyStop);

export const useDailyRun = store.use;
export const stopDaily = store.stop;

let daily: DailyBackup | null = null;
const listeners = new Set<() => void>();

function set(next: DailyBackup | null) {
  daily = next;
  for (const listener of listeners) listener();
}

/** Settings and results; null until they are loaded. */
export const useDaily = (): DailyBackup | null =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => daily,
  );

export const loadDaily = async () => set(await api.configDailyGet());
export const saveDaily = async (enabled: boolean, marks: Marks) => set(await api.configDailySet(enabled, marks));
export const dailySeen = async () => set(await api.configDailySeen());
/** The vault was locked. */
export const forgetDaily = () => set(null);

/** Read these devices now; ends with the run. */
export async function startDaily(tree: Tree, devices: DailyDevice[], byHand: boolean) {
  if (store.running() || devices.length === 0) return;
  const nodes = new Map(tree.nodes.map((n) => [n.id, n]));
  const hosts = devices.map(({ id }) => ({ id, host: nodes.get(id)?.host ?? "" }));
  const names = new Map(devices.map(({ id }) => [id, nodes.get(id)?.name ?? ""]));
  await store.start({}, hosts, names, (onEvent) => api.configDailyStart(daily ? inOrder(devices, daily) : devices, byHand ? PARALLEL.byHand : PARALLEL.alone, byHand, onEvent));
  // Not after a lock: that has forgotten everything.
  if (daily) await loadDaily();
}

/** Read what it is time for. Called every minute while the vault is open and nothing else runs. */
export async function checkDaily(tree: Tree) {
  if (store.running() || !daily?.enabled) return;
  try {
    // A backup by hand may have read some of them.
    await loadDaily();
    if (!daily?.enabled) return;
    const kinds = knownKinds(tree, tree.nodes.filter(canRun), await api.deviceKinds());
    const due = daily ? dueDevices(chosenDevices(tree, daily.marks, kinds), daily, Date.now()) : [];
    await startDaily(tree, due, false);
  } catch {
    // The vault was locked in between; the next check comes in a minute.
  }
}
