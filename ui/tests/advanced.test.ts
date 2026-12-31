import assert from "node:assert/strict";
import { test } from "node:test";
import { hiddenSettings, menuFor, resolveAdvanced } from "../src/advanced.ts";
import type { AppSettings } from "../src/api.ts";

test("an update keeps showing everything, a new installation starts in basic mode", () => {
  assert.equal(resolveAdvanced(null, true), true);
  assert.equal(resolveAdvanced(null, false), false);
  for (const usedBefore of [true, false]) {
    assert.equal(resolveAdvanced(true, usedBefore), true);
    assert.equal(resolveAdvanced(false, usedBefore), false);
  }
});

const defaults = {
  general: { tab_show_protocol: false, single_instance: true, beta_updates: false, host_check_auto: false, host_status_interval_secs: 60 },
  terminal: { scrollback: 5000, paste_confirm: "always", unsaved_warning: true, highlight: true, font_size: 14 },
  logging: { ssh_auto_log: false, dir: null, strip_ansi: true, timestamps: false, max_file_mb: 10, max_file_lines: 100_000, max_total_mb: 1000, keep_days: 0 },
  smb: { enabled: true, require_encryption: false },
  display: { reconnect_attempts: 3 },
  security: { ask_new_host_keys: true, check_rdp_certificates: true },
  commands: { packs: {} },
} as unknown as AppSettings;

test("a setting that was changed stays visible, with those that belong to it", () => {
  const all = hiddenSettings(defaults, defaults);
  assert.ok(all.has("general.host_status_interval_secs") && all.has("commands.packs") && all.has("logging.keep_days"));
  assert.ok(!all.has("terminal.font_size"));
  // Whether servers are checked is for everyone to see.
  assert.deepEqual([...all].filter((key) => key.startsWith("security.")), ["security.modern_ssh_only"]);

  const changed = { ...defaults, general: { ...defaults.general, host_check_auto: true }, commands: { packs: { cisco: false } } } as AppSettings;
  const hidden = hiddenSettings(changed, defaults);
  assert.ok(!hidden.has("general.host_check_auto") && !hidden.has("general.host_status_interval_secs") && !hidden.has("commands.packs"));
  assert.ok(hidden.has("general.single_instance"));
});

test("logs that start by themselves show the limits that delete them", () => {
  const hidden = hiddenSettings({ ...defaults, logging: { ...defaults.logging, ssh_auto_log: true } } as AppSettings, defaults);
  assert.ok(!hidden.has("logging.max_total_mb"));
  assert.ok(hidden.has("logging.strip_ansi"));
});

test("basic menus lose their advanced entries, empty submenus and spare separators", () => {
  const item = (label: string, more = {}) => ({ label, ...more });
  const items = [
    item("a", { advanced: true }),
    "separator" as const,
    item("connect"),
    "separator" as const,
    item("devices", { submenu: [item("x", { advanced: true })] }),
    "separator" as const,
    item("tools", { submenu: [item("port"), "separator" as const, item("own", { advanced: true })] }),
    "separator" as const,
    item("b", { advanced: true }),
  ];
  assert.equal(menuFor(items, true), items);
  assert.deepEqual(menuFor(items, false), [item("connect"), "separator", item("tools", { submenu: [item("port")] })]);
});
