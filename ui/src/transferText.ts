import { t } from "./i18n";
import { etaSeconds, formatSize, percent, splitSeconds, type Rate } from "./transferRate";

/** `12.4 MB / 48.0 MB · 26% · 3.1 MB/s · ~18 s`, as far as it is known. */
export function transferText(transferred: number, total: number | null, rate: Rate): string {
  const parts = [total ? `${formatSize(transferred)} / ${formatSize(total)}` : formatSize(transferred)];
  const pct = percent(transferred, total);
  if (pct !== null) parts.push(t("sftp.percent", { n: Math.floor(pct) }));
  if (rate.speed !== null) parts.push(`${formatSize(rate.speed)}/s`);
  const eta = etaSeconds(rate.speed, transferred, total);
  if (eta !== null) {
    const { h, m, s } = splitSeconds(eta);
    parts.push(h > 0 ? t("sftp.eta_h", { h, m }) : m > 0 ? t("sftp.eta_m", { m, s }) : t("sftp.eta_s", { s }));
  }
  return parts.join(" \u00b7 ");
}
