// Speed limits to choose from for SFTP transfers.
import { t } from "./i18n";
import { formatSize } from "./transferRate";

const KB = [0, 256, 512, 1024, 2048, 5120, 10240, 25600];

/** In KB per second, 0 = no limit; with the chosen one, whatever it is. */
export const SPEEDS = (now: number): number[] => (KB.includes(now) ? KB : [...KB, now].sort((a, b) => a - b));
export const speedText = (kb: number): string => (kb === 0 ? t("settings.sftp_speed.none") : `${formatSize(kb * 1024)}/s`);
