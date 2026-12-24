// The list of devices whose configuration is backed up, while the app is open:
// what is in it, the run that reads them and what the status bar says about it.
// One run at a time, started by hand or once a day by itself.
import { useSyncExternalStore } from "react";
import { api, type DailyBackup, type DeviceReport, type Tree } from "./api";
import { canRun } from "./bulkRun";
import { knownKinds } from "./configBackup";
import { dueDevices, inOrder, listed, readable, type ListDevice, type Marks } from "./configList";
import { deviceRunStore, type DeviceRow } from "./deviceRunStore";

export type ConfigRow = DeviceRow<DeviceReport>;

/** Fewer at a time when nobody waits for it. */
const PARALLEL = { byHand: 5, daily: 3 };

const store = deviceRunStore<DeviceReport, { byHand: boolean }>(
  { state: "skipped", version: null, before: null, added: 0, removed: 0, cut: false, answer: null, error: null, problem: null, ms: 0 },
  () => api.configDailyStop(true),
);

export const useConfigRun = store.use;
export const stopConfigRun = store.stop;
/** What it brought was deleted. */
export const clearConfigRun = store.clear;

interface State {
  /** Null until it is loaded. */
  list: DailyBackup | null;
  /** A backup by hand has ended and nobody has seen it. */
  done: boolean;
}
let state: State = { list: null, done: false };
let byHand = false;
/** Ends with the run. */
let ended: Promise<void> = Promise.resolve();
/** Windows that show the run. */
let watchers = 0;
const listeners = new Set<() => void>();

function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  for (const listener of listeners) listener();
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export const useConfigList = (): DailyBackup | null => useSyncExternalStore(subscribe, () => state.list);
export const useConfigDone = (): boolean => useSyncExternalStore(subscribe, () => state.done);

export const loadConfigList = async () => set({ list: await api.configDailyGet() });
export const saveConfigList = async (enabled: boolean, marks: Marks) => set({ list: await api.configDailySet(enabled, marks) });
/** Somebody has looked at what the daily run found. */
export const configNewsSeen = async () => set({ list: await api.configDailySeen() });
/** The vault was locked. */
export const forgetConfigList = () => set({ list: null, done: false });

/** Somebody is waiting for a backup. The daily run does not count. */
export const configRunning = (): boolean => byHand && store.running();

/** The run is on the screen until the returned function is called. */
export function watchConfigRun(): () => void {
  watchers++;
  if (state.done) set({ done: false });
  return () => void watchers--;
}

async function read(tree: Tree, devices: ListDevice[], hand: boolean) {
  const nodes = new Map(tree.nodes.map((n) => [n.id, n]));
  const hosts = devices.map(({ id }) => ({ id, host: nodes.get(id)?.host ?? "" }));
  const names = new Map(devices.map(({ id }) => [id, nodes.get(id)?.name ?? ""]));
  byHand = hand;
  await store.start({ byHand: hand }, hosts, names, (onEvent) => api.configDailyStart(state.list ? inOrder(devices, state.list) : devices, hand ? PARALLEL.byHand : PARALLEL.daily, hand, onEvent));
  // Not after a lock: that has forgotten everything.
  if (!state.list) return;
  if (hand && watchers === 0) set({ done: true });
  await loadConfigList().catch(() => undefined);
}

/** Read these devices now. A daily run makes way, it reads the rest later. */
export async function backUp(tree: Tree, devices: ListDevice[]) {
  if (devices.length === 0 || configRunning()) return;
  if (store.running()) {
    await api.configDailyStop(false).catch(() => undefined);
    await ended;
  }
  if (store.running()) return;
  ended = read(tree, devices, true);
  await ended;
}

/** Read what it is time for. Called every minute while the vault is open and nothing else runs. */
export async function checkDaily(tree: Tree) {
  if (store.running() || !state.list?.enabled) return;
  try {
    const kinds = knownKinds(tree, tree.nodes.filter(canRun), await api.deviceKinds());
    const { list } = state;
    if (store.running() || !list?.enabled) return;
    const due = dueDevices(readable(listed(tree, list.marks, kinds).devices, kinds), list, Date.now());
    if (due.length === 0) return;
    ended = read(tree, due, false);
    await ended;
  } catch {
    // The vault was locked in between; the next check comes in a minute.
  }
}
