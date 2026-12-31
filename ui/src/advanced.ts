// Basic and advanced mode: basic hides what most people do not need. Nothing is
// switched off by it, and what is in use stays visible. Plain logic, also run by
// `npm --prefix ui test`.
import type { AppSettings } from "./api";

/**
 * Mode for the stored choice. Nothing stored: whoever used the app before keeps
 * seeing everything, a new installation starts in basic mode.
 */
export const resolveAdvanced = (stored: boolean | null, usedBefore: boolean): boolean => stored ?? usedBefore;

/**
 * Settings only for advanced mode. The keys of one group belong together: when one
 * of them was changed, all of them are shown in basic mode too.
 */
const ADVANCED_SETTINGS: { [S in keyof AppSettings]?: (keyof AppSettings[S])[][] } = {
  general: [["tab_show_protocol"], ["single_instance"], ["beta_updates"], ["host_check_auto", "host_status_interval_secs"]],
  terminal: [["scrollback"], ["paste_confirm"], ["unsaved_warning"], ["highlight"]],
  logging: [
    ["strip_ansi", "timestamps"],
    // They delete old logs, so they are shown as soon as logs start by themselves.
    ["ssh_auto_log", "max_file_mb", "max_file_lines", "max_total_mb", "keep_days"],
  ],
  security: [["modern_ssh_only"]],
  smb: [["require_encryption"]],
  display: [["reconnect_attempts"]],
  commands: [["packs"]],
};

/** Settings (`section.key`) that basic mode leaves out: every advanced one that still has its default. */
export function hiddenSettings(settings: AppSettings, defaults: AppSettings): Set<string> {
  const hidden = new Set<string>();
  for (const [section, groups] of Object.entries(ADVANCED_SETTINGS)) {
    const now = settings[section as keyof AppSettings] as Record<string, unknown>;
    const usual = defaults[section as keyof AppSettings] as Record<string, unknown>;
    for (const group of groups as string[][]) {
      if (group.some((key) => JSON.stringify(now[key]) !== JSON.stringify(usual[key]))) continue;
      for (const key of group) hidden.add(`${section}.${key}`);
    }
  }
  return hidden;
}

interface Entry {
  advanced?: boolean;
  submenu?: (Entry | "separator")[];
}

/** Entries of a menu for the mode, without submenus left empty and separators left over. */
export function menuFor<T extends Entry>(items: (T | "separator")[], advanced: boolean): (T | "separator")[] {
  if (advanced) return items;
  const shown: (T | "separator")[] = [];
  for (const item of items) {
    if (item === "separator") {
      if (shown.length > 0 && shown.at(-1) !== "separator") shown.push(item);
    } else if (!item.advanced) {
      const submenu = item.submenu && menuFor(item.submenu, advanced);
      if (submenu?.length !== 0) shown.push(submenu ? { ...item, submenu } : item);
    }
  }
  if (shown.at(-1) === "separator") shown.pop();
  return shown;
}
