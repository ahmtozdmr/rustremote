// The backup of device configurations that is running.
import { api, type ConfirmedDevice, type DeviceReport } from "./api";
import { deviceRunStore, type DeviceRow, type DeviceRun } from "./deviceRunStore";

export type ConfigRow = DeviceRow<DeviceReport>;
export type ConfigRun = DeviceRun<DeviceReport, object>;

const store = deviceRunStore<DeviceReport, object>({ state: "skipped", version: null, before: null, added: 0, removed: 0, cut: false, answer: null, error: null, ms: 0 });

export const useConfigRun = store.use;
export const configRunning = store.running;
export const stopConfigRun = store.stop;
export const clearConfigRun = store.clear;

export const startConfigRun = (devices: ConfirmedDevice[], names: ReadonlyMap<string, string>, parallel: number) =>
  store.start({}, devices, names, (onEvent) => api.configBackupStart(devices, parallel, onEvent));
