import assert from "node:assert/strict";
import { test } from "node:test";
import { confirmStep, DeviceWatch, MINUTE_MS, openMatters } from "../src/deviceWatch.ts";

/** Plays a session: `prompt|command` lines are typed, others are output; `+n` lets n seconds pass. */
function play(script: string, watch = new DeviceWatch()) {
  let now = 1_000_000;
  for (const raw of script.trim().split("\n")) {
    const line = raw.trim();
    if (/^\+\d+$/.test(line)) {
      now += Number(line.slice(1)) * 1000;
      continue;
    }
    const at = line.indexOf("|");
    if (at >= 0) {
      watch.cursor(line.slice(0, at), now);
      watch.line(line.slice(0, at) + line.slice(at + 1), now);
    } else watch.line(line, now);
  }
  const state = watch.state();
  return { watch, now, state, left: state.rollback ? (state.rollback.until - now) / 1000 : null };
}

test("Junos: the countdown starts with what the device says, and ends with its commit", () => {
  const start = `
    ops@sw1> |configure
    Entering configuration mode
    [edit]
    ops@sw1# |set vlans v20 vlan-id 20
    [edit]
    ops@sw1# |commit confirmed 5
    +20
    commit confirmed will be automatically rolled back in 5 minutes unless confirmed
    commit complete
    +60`;
  const run = play(start);
  assert.deepEqual([run.left, run.state.rollback?.state, run.state.rollback?.device, run.state.rollback?.approx], [240, "running", "sw1", false]);
  assert.equal(run.state.unsaved, null);
  const confirmed = play(`${start}
    # commit confirmed will be rolled back in 4 minutes
    [edit]
    ops@sw1# |commit
    commit complete`);
  assert.equal(confirmed.state.rollback?.state, "confirmed");
});

test("Junos: a commit without its answer, or one that failed, confirms nothing", () => {
  const start = `
    ops@sw1# |commit confirmed
    commit confirmed will be automatically rolled back in 10 minutes unless confirmed
    commit complete`;
  assert.equal(play(`${start}\nops@sw1# |commit`).state.rollback?.state, "running");
  assert.equal(play(`${start}\nops@sw1# |commit\nerror: configuration check-out failed\n[edit]\nops@sw1# |`).state.rollback?.state, "running");
  // Juniper's documentation says that it confirms too, but the device does not say so.
  assert.equal(play(`${start}\nops@sw1# |commit check\nconfiguration check succeeds\n[edit]\nops@sw1# |`).state.rollback?.state, "sent");
});

test("Junos: the device rolled back", () => {
  const run = play(`
    ops@sw1# |commit confirmed 1
    commit confirmed will be automatically rolled back in 1 minutes unless confirmed
    commit complete
    +61
    Broadcast Message from root@sw1
    Commit was not confirmed; automatic rollback complete.`);
  assert.equal(run.state.rollback?.state, "reverted");
});

test("Junos: a failed commit confirmed starts nothing", () => {
  assert.equal(play(`
    ops@sw1# |commit confirmed 5
    error: Could not parse
    error: configuration check-out failed
    [edit]
    ops@sw1# |`).state.rollback, null);
});

test("Huawei: trial with the time from the device, confirmed only by its own status", () => {
  const start = `
    [~sw-ce]|vlan 30
    [*sw-ce-vlan30]|commit trial 120
    Info: The system enters the trial configuration mode.
    The system will revert to previous configuration if the trial configuration is not confirmed in 120 seconds.
    [~sw-ce-vlan30]|
    +30`;
  const run = play(start);
  assert.deepEqual([run.left, run.state.rollback?.state], [90, "running"]);
  const sent = play(`${start}\n[~sw-ce-vlan30]|commit\n[~sw-ce-vlan30]|`);
  assert.equal(sent.state.rollback?.state, "sent");
  const known = play(`${start}\n[~sw-ce-vlan30]|commit\n[~sw-ce-vlan30]|display configuration trial status\nTrial status: INACTIVE\n[~sw-ce-vlan30]|`);
  assert.equal(known.state.rollback?.state, "confirmed");
  const asked = play(`${start}\n[~sw-ce-vlan30]|display configuration trial status\nTrial status: ACTIVE\nTrial time left (sec): 51\n[~sw-ce-vlan30]|`);
  assert.deepEqual([asked.left, asked.state.rollback?.state], [51, "running"]);
  // No longer active, but nobody confirmed it here: not known how it ended.
  assert.equal(play(`${start}\n[~sw-ce]|display configuration trial status\nTrial status: INACTIVE\n[~sw-ce]|`).state.rollback?.state, "over");
});

test("Huawei: without the sentence the default time counts, marked as not exact", () => {
  const run = play("[*sw-ce]|commit trial\n[~sw-ce]|");
  assert.deepEqual([run.left, run.state.rollback?.approx], [600, true]);
  assert.equal(play("[sw-s]|commit trial\n^\nError: Unrecognized command found at '^' position.\n[sw-s]|").state.rollback, null);
});

test("Cisco: revert timer", () => {
  const start = `
    sw1#|conf t revert timer 5
    Rollback Confirmed Change: Backing up current running config to flash:rollback-0
    Enter configuration commands, one per line.  End with CNTL/Z.
    sw1(config)#|`;
  const run = play(start);
  assert.deepEqual([run.left, run.state.rollback?.kind], [300, "cisco"]);
  assert.equal(play(`${start}\nsw1(config)#|end\nsw1#|configure confirm\nsw1#|`).state.rollback?.state, "sent");
  assert.equal(play(`${start}\nsw1#|configure confirm\nsw1#|show archive config rollback timer\n%No Rollback Confirmed Change pending\nsw1#|`).state.rollback?.state, "confirmed");
  assert.equal(play("sw1#|conf t revert timer 5\n^\n% Invalid input detected at '^' marker.\nsw1#|").state.rollback, null);
  const log = play(`${start}\n+240\n*Dec 31 01:20:10.736: %ARCHIVE_DIFF-5-ROLLBK_CNFMD_CHG_ROLLBACK_START: Start rolling to: flash:rollback-0`);
  assert.equal(log.state.rollback?.state, "reverted");
});

test("FortiGate: revert mode counts from the earliest moment and reminds of the setting", () => {
  const start = `
    fw1 # |config system global
    fw1 (global) # |set cfg-save revert
    fw1 (global) # |set cfg-revert-timeout 300
    fw1 (global) # |end
    fw1 # |`;
  const run = play(start);
  assert.deepEqual([run.left, run.state.rollback?.approx, run.state.unsaved?.kind], [300, true, "cfg_save"]);
  const saved = play(`${start}\nfw1 # |execute cfg save\nfw1 # |`);
  assert.deepEqual([saved.state.rollback?.state, saved.state.unsaved?.kind], ["sent", "cfg_save"]);
  // Later changes start it again.
  const again = play(`${start}\nfw1 # |execute cfg save\nfw1 # |config system interface\nfw1 (interface) # |end\n+100\nfw1 # |config firewall policy\nfw1 (policy) # |edit 1\nfw1 (1) # |set status disable\nfw1 (1) # |end\nfw1 # |`);
  assert.deepEqual([again.left, again.state.rollback?.state], [300, "running"]);
  const off = play(`${start}\nfw1 # |execute cfg save\nfw1 # |config system global\nfw1 (global) # |set cfg-save automatic\nfw1 (global) # |end\nfw1 # |`);
  assert.deepEqual([off.state.rollback, off.state.unsaved], [null, null]);
});

test("Cisco: changes are unsaved until the device says [OK]", () => {
  const change = "sw1#|conf t\nsw1(config)#|interface Gi1/0/1\nsw1(config-if)#|description kat 3\nsw1(config-if)#|end\nsw1#|";
  assert.deepEqual(play(change).state.unsaved, { device: "sw1", kind: "save", command: "write memory", tried: false });
  assert.equal(play(`${change}\nsw1#|wr\nBuilding configuration...\n[OK]\nsw1#|`).state.unsaved, null);
  assert.equal(play(`${change}\nsw1#|copy run start\nDestination filename [startup-config]?\nBuilding configuration...\n[OK]\nsw1#|`).state.unsaved, null);
  assert.equal(play(`${change}\nsw1#|copy running-config startup-config\n[########################################] 100%\nCopy complete.\nsw1#|`).state.unsaved, null);
  // The device did not say that it was saved.
  assert.equal(play(`${change}\nsw1#|write memory\nsw1#|`).state.unsaved?.tried, true);
  assert.equal(play(`${change}\nsw1#|write memory\nstartup-config file open failed (Device or resource busy)\nsw1#|`).state.unsaved?.tried, true);
  // A change after saving counts again.
  assert.equal(play(`${change}\nsw1#|wr\n[OK]\nsw1#|conf t\nsw1(config)#|vlan 30\nsw1(config-vlan)#|`).state.unsaved?.kind, "save");
});

test("looking around in the configuration mode is no change, neither is a refused line", () => {
  assert.equal(play("sw1#|conf t\nsw1(config)#|do show version\nVersion 15\nsw1(config)#|show vlan\nsw1(config)#|exit\nsw1#|").state.unsaved, null);
  assert.equal(play("sw1(config)#|vlam 20\n^\n% Invalid input detected at '^' marker.\nsw1(config)#|end\nsw1#|").state.unsaved, null);
  assert.equal(play("<sw1>|system-view\n[sw1]|display vlan\n[sw1]|quit\n<sw1>|").state.unsaved, null);
});

test("Huawei: unsaved and not committed", () => {
  const change = "[sw1]|vlan 20\n[sw1-vlan20]|quit\n[sw1]|quit\n<sw1>|";
  assert.deepEqual(play(change).state.unsaved, { device: "sw1", kind: "save", command: "save", tried: false });
  assert.equal(play(`${change}save\nThe current configuration will be written to the device.\nAre you sure to continue?[Y/N]y\nInfo: Save the configuration successfully.\n<sw1>|`).state.unsaved, null);
  assert.equal(play("[~sw1]|vlan 20\n[*sw1-vlan20]|").state.unsaved?.kind, "commit");
  assert.equal(play("[~sw1]|vlan 20\n[*sw1-vlan20]|commit\n[~sw1-vlan20]|").state.unsaved?.kind, "save");
});

test("Juniper and Palo Alto: not committed", () => {
  assert.equal(play("ops@sw1# |set vlans v20 vlan-id 20\n[edit]\nops@sw1# |").state.unsaved?.kind, "commit");
  assert.equal(play("ops@sw1# |set vlans v20 vlan-id 20\nops@sw1# |commit and-quit\ncommit complete\nExiting configuration mode\nops@sw1> |").state.unsaved, null);
  assert.equal(play("admin@PA-220# |set deviceconfig system hostname x\nadmin@PA-220# |commit\nCommit job 5 is in progress.\nConfiguration committed successfully\nadmin@PA-220# |").state.unsaved, null);
  assert.equal(play("ops@sw1# |show | compare\nops@sw1# |").state.unsaved, null);
});

test("text of another device or of a file is not taken for a command", () => {
  assert.equal(play("sw1#|show log\ncore(config)#vlan 5\nops@x# commit confirmed 5\nsw1#|").state.unsaved, null);
});

test("a hop to a second device keeps what is open on the first", () => {
  const run = play("sw1(config)#|vlan 5\nsw1(config)#|end\nsw1#|ssh core\ncore#|show version\ncore#|");
  assert.equal(run.state.unsaved?.device, "sw1");
});

test("the confirmation is only for the prompt it belongs to", () => {
  const junos = play("ops@sw1# |commit confirmed 5\ncommit confirmed will be automatically rolled back in 5 minutes unless confirmed\ncommit complete").state.rollback!;
  assert.deepEqual(confirmStep(junos, "ops@sw1# "), { command: "commit" });
  assert.deepEqual(confirmStep(junos, "ops@sw1> "), { need: "config" });
  assert.deepEqual(confirmStep(junos, "ops@sw1# set vlans"), { need: "prompt" });
  assert.deepEqual(confirmStep(junos, "ops@sw2# "), { need: "device" });
  const cisco = play("sw1#|conf t revert timer 5\nRollback Confirmed Change: Backing up current running config to flash:x\nsw1(config)#|").state.rollback!;
  assert.deepEqual(confirmStep(cisco, "sw1#"), { command: "configure confirm" });
  assert.deepEqual(confirmStep(cisco, "sw1(config)#"), { command: "do configure confirm" });
  const forti = play("fw1 # |config system global\nfw1 (global) # |set cfg-save revert\nfw1 (global) # |end\nfw1 # |").state.rollback!;
  assert.deepEqual([forti.until, confirmStep(forti, "fw1 (policy) # ")], [1_000_000 + 10 * MINUTE_MS, { need: "exec" }]);
  assert.deepEqual(confirmStep(forti, "fw1 # "), { command: "execute cfg save" });
});

test("the person can put the countdown away", () => {
  const { watch } = play("[*sw-ce]|commit trial\n[~sw-ce]|");
  watch.dismiss("sw-ce");
  assert.equal(watch.state().rollback, null);
});

test("closing the terminal names what is still open", () => {
  const { state, now } = play("[*sw-ce]|commit trial 90\n[~sw-ce]|\n[~sw-ce]|vlan 5\n[~sw-ce]|");
  assert.deepEqual(openMatters(state, true, now).map((m) => [m.key, m.minutes]), [["rollback.close", 2], ["unsaved.save", 0]]);
  assert.deepEqual(openMatters(state, false, now + 91_000), []);
});

test("a terminal that moves to another window takes its countdown along, also in the middle of an answer", () => {
  const first = play(`
    ops@sw1# |commit confirmed 5
    commit confirmed will be automatically rolled back in 5 minutes unless confirmed
    commit complete
    [edit]
    ops@sw1# |commit`);
  const moved = new DeviceWatch();
  moved.load(JSON.parse(JSON.stringify(first.watch.saved())));
  assert.deepEqual(moved.state(), first.watch.state());
  assert.equal(play("commit complete", moved).state.rollback?.state, "confirmed");
});

test("a window that is gone leaves what the tab knew, until the device answers", () => {
  const { state } = play(`
    ops@sw1# |commit confirmed 5
    commit confirmed will be automatically rolled back in 5 minutes unless confirmed
    commit complete`);
  const kept = () => {
    const watch = new DeviceWatch();
    watch.load({ devices: [], command: null, kept: state });
    return watch;
  };
  assert.equal(kept().state().rollback?.state, "running");
  assert.equal(play("ops@other# |\nops@other# |commit\ncommit complete", kept()).state.rollback?.state, "running");
  assert.equal(play("ops@sw1# |\nops@sw1# |commit\ncommit complete", kept()).state.rollback?.state, "confirmed");
  const watch = kept();
  watch.dismiss("sw1");
  assert.equal(watch.state().rollback, null);
});
