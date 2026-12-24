import assert from "node:assert/strict";
import { test } from "node:test";
import { isQuestion, parsePrompt, refusal, sameDevice, waitingPrompt } from "../src/cli.ts";

test("prompts of devices and servers are read with their name and mode", () => {
  const cases: [string, string, string][] = [
    ["<HUAWEI>", "HUAWEI", "exec"],
    ["[HUAWEI]", "HUAWEI", "config"],
    ["[~sw1-Vlanif10]", "sw1-Vlanif10", "config"],
    ["[*sw1-GigabitEthernet0/0/1]", "sw1-GigabitEthernet0/0/1", "uncommitted"],
    ["sw1>", "sw1", "exec"],
    ["sw1#", "sw1", "exec"],
    ["sw1(config)#", "sw1", "config"],
    ["sw1(config-if-range)# ", "sw1", "config"],
    ["RP/0/RP0/CPU0:xr1(config)#", "xr1", "config"],
    ["ops@ank-sw2> ", "ank-sw2", "exec"],
    ["ops@ank-sw2# ", "ank-sw2", "config"],
    ["admin@PA-220(active)> ", "PA-220", "exec"],
    ["FGT60F # ", "FGT60F", "exec"],
    ["FGT60F (global) # ", "FGT60F", "config"],
    ["FGT60F (port1) $ ", "FGT60F", "config"],
    ["oper@pve1:~$ ", "pve1", "shell"],
    ["root@pve1:/etc/ssh# ", "pve1", "shell"],
    ["[oper@db1 log]$ ", "db1", "shell"],
  ];
  for (const [line, name, mode] of cases) {
    const p = parsePrompt(line);
    assert.deepEqual([p?.name, p?.mode, p?.rest], [name, mode, ""], line);
  }
});

test("a command after the prompt is given back, and then the cursor waits behind no prompt", () => {
  assert.equal(parsePrompt("sw1(config)#interface vlan 10")?.rest, "interface vlan 10");
  assert.equal(parsePrompt("ops@sw1# commit confirmed 5")?.rest, "commit confirmed 5");
  assert.equal(parsePrompt("[~sw1]commit trial 300")?.rest, "commit trial 300");
  assert.equal(parsePrompt("FGT (global) # set cfg-save revert")?.rest, "set cfg-save revert");
  assert.equal(waitingPrompt("sw1(config)#int"), null);
  assert.equal(waitingPrompt("sw1(config)# ")?.name, "sw1");
});

test("ordinary output is no prompt", () => {
  for (const line of ["", "####", "[edit]", "[edit interfaces]", "{master:0}", "Building configuration...", "progress 40%", "--More--", "  ---- More ----", "---(more)---", "Password:", "Continue? [Y/N]:", "> ", "[OK]", "[yes/no]", "[confirm]"])
    assert.equal(waitingPrompt(line), null, line);
});

test("questions are told from prompts", () => {
  for (const line of ["Change now? [Y/N]:", "Proceed with reload? [confirm]", "Password:", "Destination filename [startup-config]? ", "Do you want to continue? (y/n)", "Are you sure? [no]:"]) assert.ok(isQuestion(line), line);
  for (const line of ["sw1#", "<HUAWEI>", "building", ""]) assert.ok(!isQuestion(line), line);
});

test("a device stays the same through its views, another one does not", () => {
  const p = (line: string) => parsePrompt(line)!;
  assert.ok(sameDevice(p("<sw1>"), p("[~sw1-Vlanif10]")));
  assert.ok(sameDevice(p("[sw1-GE0/0/1]"), p("[sw1-GE0/0/2]")));
  assert.ok(sameDevice(p("sw1#"), p("sw1(config-if)#")));
  assert.ok(!sameDevice(p("sw1#"), p("sw2#")));
  assert.ok(!sameDevice(p("sw1#"), p("sw1-2#")));
  assert.ok(!sameDevice(p("<sw1>"), p("<core>")));
});

test("an answer that refuses the line is found, for every maker", () => {
  for (const line of [
    "% Invalid input detected at '^' marker.",
    "% Incomplete command.",
    '% Ambiguous command:  "sh"',
    "%Error opening tftp://10.0.0.1/x (Timed out)",
    "Error: Unrecognized command found at '^' position.",
    " Error:Too many parameters found at '^' position.",
    "% Unrecognized command found at '^' position.",
    "Error: The VLAN does not exist.",
    "unknown command.",
    "syntax error, expecting <statement> or <identifier>.",
    "error: configuration check-out failed",
    "invalid value: 5000",
    "missing argument.",
    "command parse error before 'foo'",
    "Command fail. Return code -61",
    "Unknown action 0",
    "node_check_object fail! for name lan1",
    "object set operator error, -56 discard the setting",
    "value parse error before 'x'",
    "entry not found in datasource",
    "Unknown command: foo",
    "Invalid syntax.",
    "Server error : set failed, may need to override template object",
    "bash: foo: command not found",
    "-bash: syntax error near unexpected token `('",
    "Invalid input: foo",
    "Command rejected: Bad VLAN list",
    "Command authorization failed.",
    "Permission denied",
  ])
    assert.equal(refusal([line]), line.trim(), line);
  assert.equal(refusal(["               ^", "something new"]), "something new");
  assert.equal(refusal(["               ^"]), "^");
});

test("a warning stops as well, information and log lines do not", () => {
  assert.equal(refusal(["%Warning: portfast should only be enabled on ports connected to a single host."]), "%Warning: portfast should only be enabled on ports connected to a single host.");
  assert.equal(refusal(["Warning: This interface has been added to the VLAN."]), "Warning: This interface has been added to the VLAN.");
  for (const line of [
    "Info: The operation may take a few seconds.",
    "%SYS-5-CONFIG_I: Configured from console by admin",
    "*Mar  1 00:01:02.123: %LINK-3-UPDOWN: Interface Vlan10, changed state to down",
    "[edit]",
    "commit complete",
    "     0 input errors, 0 CRC, 0 frame",
    "Enter configuration commands, one per line.  End with CNTL/Z.",
    "",
  ])
    assert.equal(refusal([line]), null, line);
});
