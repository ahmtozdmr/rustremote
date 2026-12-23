import assert from "node:assert/strict";
import { test } from "node:test";
import { colourFor, highlightLine, waitingDevice } from "../src/highlight.ts";

const none = new Set<string>();
/** "kind:text" of every coloured part. */
const parts = (line: string, devices = none) => highlightLine(line, devices).map((s) => `${s.kind}:${line.slice(s.start, s.end)}`);

test("shell prompts and commands", () => {
  assert.deepEqual(parts("user@host:~/a b$ ls -la /etc"), ["prompt:user@host:~/a b$", "command:ls", "option:-la"]);
  assert.deepEqual(parts("[root@srv log]# sudo tail -f x | grep --color err"), [
    "prompt:[root@srv log]#",
    "command:sudo",
    "command:tail",
    "option:-f",
    "command:grep",
    "option:--color",
  ]);
  assert.deepEqual(parts("[admin@MikroTik] > ping 10.0.0.1"), ["prompt:[admin@MikroTik] >", "command:ping", "address:10.0.0.1"]);
  assert.deepEqual(parts("admin@junos> show version"), ["prompt:admin@junos>", "command:show"]);
  assert.deepEqual(parts('root@h:~# echo "a; b" && make'), ["prompt:root@h:~#", "command:echo", "command:make"]);
  assert.deepEqual(parts("mail to user@host.com today"), []);
});

test("a device prompt counts once the cursor waited behind it", () => {
  assert.equal(waitingDevice("Switch#"), "Switch");
  assert.equal(waitingDevice("Switch(config-if)# "), "Switch");
  assert.equal(waitingDevice("RP/0/0/CPU0:xr1#"), "RP/0/0/CPU0:xr1");
  assert.equal(waitingDevice("FGT (port1) # "), "FGT");
  assert.equal(waitingDevice("<HUAWEI>"), "HUAWEI");
  assert.equal(waitingDevice("[~HUAWEI-GE1/0/1]"), "HUAWEI-GE1/0/1");
  assert.equal(waitingDevice("Password: "), null);
  assert.equal(waitingDevice("Switch#show"), null);

  assert.deepEqual(parts("Switch#show ip route"), []);
  const known = new Set(["Switch", "HUAWEI"]);
  assert.deepEqual(parts("Switch#show ip route", known), ["prompt:Switch#", "command:show"]);
  assert.deepEqual(parts("Switch(config-if)#no shutdown", known), ["prompt:Switch(config-if)#", "command:no"]);
  assert.deepEqual(parts("<HUAWEI>display version", known), ["prompt:<HUAWEI>", "command:display"]);
  assert.deepEqual(parts("<html>", known), []);
});

test("states in the output", () => {
  assert.deepEqual(parts("Vlan1 is administratively down, line protocol is up"), ["error:down", "ok:up"]);
  assert.deepEqual(parts("Gi1/0/1  notconnect  Gi1/0/2  connected  Gi1/0/3 err-disabled"), [
    "warning:notconnect",
    "ok:connected",
    "error:err-disabled",
  ]);
  assert.deepEqual(parts("ERROR: Permission denied"), ["error:ERROR", "error:denied"]);
  assert.deepEqual(parts("bash: foo: command not found"), ["error:not found"]);
  assert.deepEqual(parts("service is not running"), ["error:not running"]);
  assert.deepEqual(parts("     Active: active (running)"), ["ok:active", "ok:running"]);
});

test("words inside names and good news stay plain", () => {
  assert.deepEqual(parts("error.log /var/failed/x my-error-page up.sh setup cooking"), []);
  assert.deepEqual(parts("0 errors, no warnings, 0 input errors, OK? Method"), []);
});

test("addresses", () => {
  assert.deepEqual(parts("inet 192.0.2.10/24 brd 192.0.2.255"), ["address:192.0.2.10/24", "address:192.0.2.255"]);
  assert.deepEqual(parts("from 10.1.2.3: icmp, 10.1.2.3:443."), ["address:10.1.2.3", "address:10.1.2.3"]);
  assert.deepEqual(parts("inet6 fe80::1/64 and 2001:db8:0:0:0:0:0:1"), ["address:fe80::1/64", "address:2001:db8:0:0:0:0:0:1"]);
  assert.deepEqual(parts("12:34:56 v1.2.3.4.5 300.1.1.1 std::vec 1.2.3 00:1a:2b:3c:4d:5e"), []);
});

test("huge lines are skipped", () => {
  assert.deepEqual(parts("error ".repeat(1000)), []);
});

test("colours come from the theme, else fit its background", () => {
  assert.equal(colourFor("error", { background: "#000000", red: "#dc322f" }), "#dc322f");
  assert.equal(colourFor("error", { background: "#020617" }), "#ff6b6b");
  assert.equal(colourFor("error", { background: "#ffffff" }), "#b91c1c");
  assert.equal(colourFor("error", undefined), "#ff6b6b");
  // Zenburn's red is hard to see on its background; a dimmer bright variant is no help.
  assert.equal(colourFor("error", { background: "#3f3f3f", red: "#705050", brightRed: "#dca3a3" }), "#dca3a3");
  assert.equal(colourFor("error", { background: "#3f3f3f", red: "#705050", brightRed: "#604040" }), "#705050");
});
