// The reading of devices that is running: for a check or for the inventory.
import { api, type ConfirmedDevice, type ReadPurpose, type ReadReport } from "./api";
import { deviceRunStore, type DeviceRow, type DeviceRun } from "./deviceRunStore";

interface ReadInfo {
  purpose: ReadPurpose["type"];
  /** The check, once it is known; none if nothing was read for it. */
  check: string | null;
}

export type ReadRow = DeviceRow<ReadReport>;
export type ReadRun = DeviceRun<ReadReport, ReadInfo>;

const store = deviceRunStore<ReadReport, ReadInfo>({ state: "skipped", ended: null, answered: 0, understood: 0, asked: 0, answer: null, error: null, ms: 0 });

export const useReadRun = store.use;
export const readRunning = store.running;
export const stopReadRun = store.stop;
export const clearReadRun = store.clear;

export const startReadRun = (purpose: ReadPurpose, devices: ConfirmedDevice[], names: ReadonlyMap<string, string>, parallel: number) =>
  store.start({ purpose: purpose.type, check: purpose.type === "inventory" ? null : purpose.check }, devices, names, async (onEvent) => {
    const check = await api.deviceReadStart(purpose, devices, parallel, onEvent);
    return check ? { check } : undefined;
  });
