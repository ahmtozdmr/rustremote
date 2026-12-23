import type { AppInfo } from "./api";
import { t } from "./i18n";

/** How this copy was installed, for display. */
export function runMode(info: AppInfo): string {
  if (info.store) return t("settings.store");
  return info.portable ? t("settings.portable") : t("settings.installed");
}
