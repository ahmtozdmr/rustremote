import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { isDevice, LinePaste, oddCharacters, pasteLines, pastePlan, riskyLines, type PasteState } from "../src/safePaste.ts";

/** A device that answers a line some time after it was sent. */
function device(prompt: string, answers: Record<string, string[] | { cursor: string; lines?: string[] }> = {}, echo = true) {
  const d = {
    sent: [] as string[],
    prompt,
    /** Complete lines since the last one was sent, and the line of the cursor. */
    lines: [] as string[],
    cursor: prompt,
    below: true,
    delay: 50,
    send(text: string) {
      d.sent.push(text);
      const before = d.cursor;
      d.lines = [];
      d.below = false;
      const known = Object.hasOwn(answers, text);
      const answer = known ? answers[text]! : [];
      if (known && Array.isArray(answer) && answer[0] === "silent") return;
      setTimeout(() => {
        const to = /^(?:hostname|sysname) (\S+)/.exec(text);
        if (to) d.prompt = d.prompt.replace(/sw1/, to[1]!);
        d.below = true;
        d.lines = [echo ? before + text : before, ...(Array.isArray(answer) ? answer : (answer.lines ?? []))];
        d.cursor = Array.isArray(answer) ? d.prompt : answer.cursor;
        run.parsed();
      }, d.delay);
    },
    view: () => ({ cursor: d.cursor, below: d.below, lines: d.lines }),
  };
  let run: LinePaste;
  const states: PasteState[] = [];
  return {
    d,
    states,
    start(text: string) {
      run = new LinePaste(pasteLines(text), d, (s) => states.push(s));
      return { run, started: run.start() };
    },
    last: () => states.at(-1)!,
  };
}

function timed(name: string, body: () => void) {
  test(name, () => {
    mock.timers.enable({ apis: ["setTimeout", "Date"] });
    try {
      body();
    } finally {
      mock.timers.reset();
    }
  });
}

test("the text is cut into the lines that are sent", () => {
  assert.deepEqual(pasteLines("\r\nvlan 10\r\n\tname x\r\n\r\nexit\r\n\n"), ["vlan 10", " name x", "", "exit"]);
  assert.deepEqual(pasteLines("a\u0007b\u001b[31m\nc"), ["ab[31m", "c"]);
});

test("several lines are shown first, one line and full-screen programs are not", () => {
  const base = { confirm: "always", device: false, shell: true, fullScreen: false } as const;
  assert.equal(pastePlan("one\ntwo", base), "ask");
  assert.equal(pastePlan("one", base), "paste");
  assert.equal(pastePlan("one\n", base), "paste");
  assert.equal(pastePlan("\none\ntwo", { ...base, fullScreen: true }), "paste");
  assert.equal(pastePlan("one\ntwo", { ...base, confirm: "devices" }), "paste");
  assert.equal(pastePlan("one\ntwo", { ...base, confirm: "devices", device: true }), "ask");
  // Neither a known device nor a shell that takes a paste as one text.
  assert.equal(pastePlan("one\ntwo", { ...base, confirm: "devices", shell: false }), "ask");
  assert.equal(pastePlan("one\ntwo", { ...base, confirm: "never", device: true }), "paste");
});

test("a line end after one line would run it at once on a device, so it is left out there", () => {
  const base = { confirm: "always", device: true, shell: false, fullScreen: false } as const;
  assert.equal(pastePlan("undo vlan 10\n", base), "one");
  assert.equal(pastePlan("undo vlan 10", base), "paste");
  assert.equal(pastePlan("undo vlan 10\n", { ...base, confirm: "never" }), "paste");
});

test("a device is known by its prompt or by the name of its server", () => {
  assert.ok(isDevice("sw1(config)#", ""));
  assert.ok(isDevice("<HUAWEI>", ""));
  assert.ok(isDevice("Password:", "SSH-2.0-Cisco-1.25"));
  assert.ok(!isDevice("oper@pve1:~$ ", "SSH-2.0-OpenSSH_9.2"));
  // A firewall that is reached through OpenSSH still shows its own prompt.
  assert.ok(isDevice("ops@srx1> ", "SSH-2.0-OpenSSH_7.5"));
});

test("characters from a word processor are pointed out", () => {
  assert.deepEqual(oddCharacters(["description \u201ckat 3\u201d", "vlan\u00a010", "description Güney"]), [1, 2]);
});

timed("each line waits for the prompt of the one before it", () => {
  const { d, start, last } = device("sw1(config)#");
  assert.ok(start("vlan 10\n name kat\n exit").started);
  assert.deepEqual(d.sent, ["vlan 10"]);
  mock.timers.tick(49);
  assert.deepEqual(d.sent, ["vlan 10"]);
  for (let i = 0; i < 20; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["vlan 10", " name kat", " exit"]);
  assert.deepEqual([last().phase, last().done], ["done", 3]);
});

timed("it does not start without an empty prompt", () => {
  for (const cursor of ["sw1(config)#int", "Password:", " --More-- ", "", "> "]) {
    const { d, start } = device(cursor);
    assert.ok(!start("vlan 10\nexit").started, cursor);
    assert.deepEqual(d.sent, []);
  }
});

timed("a refused line stops it and shows the answer; the rest is not sent", () => {
  const { d, start, last } = device("sw1(config)#", { "vlam 20": ["       ^", "% Invalid input detected at '^' marker.", ""] });
  const { run } = start("vlan 10\nvlam 20\nname x\nexit");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["vlan 10", "vlam 20"]);
  assert.deepEqual(last().hold, { kind: "refused", line: 1, sent: true, text: "       ^\n% Invalid input detected at '^' marker." });
  // The person decides; the refused line is not sent again.
  assert.ok(run.resume());
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["vlan 10", "vlam 20", "name x", "exit"]);
  assert.equal(last().phase, "done");
});

timed("the last line is checked too", () => {
  const { start, last } = device("[~sw1]", { "vlan 5000": ["Error: Wrong parameter found at '^' position."] });
  start("vlan 10\nvlan 5000");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.equal(last().hold?.kind, "refused");
});

timed("a question is never answered with the next line", () => {
  const { d, start, last } = device("[sw1]", { "undo interface Vlanif10": { cursor: "Warning: delete it? Continue? [Y/N]:" } });
  const { run } = start("undo interface Vlanif10\nvlan 20");
  for (let i = 0; i < 200; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["undo interface Vlanif10"]);
  assert.equal(last().hold?.kind, "question");
  assert.ok(!run.resume(), "still no prompt");
  assert.deepEqual(d.sent, ["undo interface Vlanif10"]);
  // The person answered in the terminal.
  d.cursor = "[sw1]";
  run.parsed();
  assert.ok(run.resume());
  assert.deepEqual(d.sent, ["undo interface Vlanif10", "vlan 20"]);
});

timed("a pager stops it", () => {
  const { d, start, last } = device("sw1#", { "show run": { cursor: " --More-- " } });
  start("show run\nconf t");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent, last().hold?.kind], [["show run"], "pager"]);
});

timed("without an answer it waits and sends nothing; the person may send the next line", () => {
  const { d, start, last } = device("sw1(config)#", { "banner motd ^C": { cursor: "" }, "Yetkisiz giris yasaktir": { cursor: "" } });
  const { run } = start("banner motd ^C\nYetkisiz giris yasaktir\n^C\nvlan 10");
  for (let i = 0; i < 2000; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent.length, last().phase], [1, "waiting"]);
  assert.ok(run.force());
  mock.timers.tick(5000);
  assert.equal(d.sent.length, 2);
  assert.ok(run.force());
  // The prompt is back after `^C`: it goes on by itself.
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent.at(-1), last().phase], ["vlan 10", "done"]);
});

timed("another device in front stops it", () => {
  const { d, start, last } = device("sw1#", { "ssh core": { cursor: "core#" } });
  start("ssh core\nreload");
  for (let i = 0; i < 200; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent, last().hold?.kind], [["ssh core"], "stranger"]);
});

timed("a device that got a new name by the text is still the same", () => {
  const { d, start, last } = device("sw1(config)#");
  start("hostname kat3-sw\nvlan 10");
  for (let i = 0; i < 200; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent, last().phase], [["hostname kat3-sw", "vlan 10"], "done"]);
});

timed("a question mark would open the help of a device: the line is not sent", () => {
  const { d, start, last } = device("sw1(config)#");
  const { run } = start("vlan 10\ndescription acil?\nexit");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual(last().hold, { kind: "help", line: 1, sent: false, text: "" });
  assert.deepEqual(d.sent, ["vlan 10"]);
  run.resume();
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["vlan 10", "exit"]);
  const server = device("oper@pve1:~$ ");
  server.start("ls ?.txt\nls");
  assert.deepEqual(server.d.sent, ["ls ?.txt"]);
});

timed("a warning the person has accepted does not stop it again on the next port, an error does", () => {
  const warn = (port: string) => ["%Warning: portfast should only be enabled on ports connected to a single", " host.", `%Portfast has been configured on GigabitEthernet1/0/${port} but will only`, " have effect when the interface is in a non-trunking mode."];
  const { d, start, last } = device("sw1(config-if)#", { "portfast 1": warn("1"), "portfast 2": warn("2"), bad: ["% Invalid input detected at '^' marker."], "bad 2": ["% Invalid input detected at '^' marker."] });
  const { run } = start("portfast 1\nportfast 2\nbad\nbad 2\nexit");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent.length, last().hold?.kind], [1, "refused"]);
  run.resume();
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent.length, last().hold?.line], [3, 2]);
  run.resume();
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.equal(last().hold?.line, 3);
});

timed("a prompt that a log message drew again is not taken for the answer", () => {
  const { d, start } = device("sw1(config)#", { "vlan 10": ["silent"] });
  const { run } = start("vlan 10\nvlan 20");
  d.below = true;
  d.lines = ["sw1(config)#", "*Mar  1 00:01:02.123: %LINK-3-UPDOWN: Interface Gi1/0/3, changed state to down"];
  run.parsed();
  mock.timers.tick(1000);
  assert.deepEqual(d.sent, ["vlan 10"]);
  // Now the echo and the answer arrive.
  d.lines.push("sw1(config)#vlan 10");
  run.parsed();
  mock.timers.tick(300);
  assert.deepEqual(d.sent, ["vlan 10", "vlan 20"]);
});

timed("a key stops it, and nothing is sent after it was ended", () => {
  const { d, start, last } = device("sw1(config)#");
  const { run } = start("vlan 10\nvlan 20\nvlan 30");
  run.hold("key");
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual([d.sent, last().hold?.kind], [["vlan 10"], "key"]);
  assert.ok(run.resume());
  run.end();
  for (let i = 0; i < 100; i++) mock.timers.tick(50);
  assert.deepEqual(d.sent, ["vlan 10", "vlan 20"]);
  assert.ok(!run.resume());
});

test("the warning names the lines that stop or delete something, not every configuration", () => {
  assert.deepEqual(riskyLines(["conf t", "interface Gi1/0/1", " description x", " no shutdown", "end", "write memory"]), []);
  assert.deepEqual(riskyLines(["configure", "set vlans v20 vlan-id 20", "commit confirmed 5"]), []);
  assert.deepEqual(riskyLines(["system-view", "undo shutdown", "commit trial 120", "undo vlan 30"]), ["undo vlan 30"]);
  assert.deepEqual(riskyLines(["config system global", "set timezone 1", "end", "execute reboot"]), ["execute reboot"]);
  assert.deepEqual(riskyLines(["conf t", "interface Gi1/0/1", " shutdown", "no vlan 30", "delete vlans v20", "write erase"]), ["shutdown", "no vlan 30", "delete vlans v20", "write erase"]);
  assert.deepEqual(riskyLines(["cd /tmp", "rm -rf eski"]), ["rm -rf eski"]);
});
