import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  commandParams,
  commandSections,
  copyText,
  defaultWords,
  DEVICE_KINDS,
  fillCommand,
  groupFits,
  hasShellCharacters,
  listText,
  matchesWord,
  missingParams,
  newFromFile,
  parseCommandList,
  riskyPart,
  startValue,
  waitsForKey,
} from "../src/commands.ts";

const host = { host: "192.0.2.5", user: "root", port: "22" };

test("parameters are found once, with their default", () => {
  const params = commandParams("docker logs --tail {{lines=50}} {{ container }} # {{Container}} {{sat\u0131r=}}");
  assert.deepEqual(
    params.map((p) => [p.name, p.fallback]),
    [
      ["lines", "50"],
      ["container", null],
      ["sat\u0131r", ""],
    ],
  );
  // The default may come with a later use.
  assert.equal(commandParams("a {{x}} b {{x=1}}")[0].fallback, "1");
});

test("templates of Docker are not parameters", () => {
  for (const text of ["{{.Names}}", "{{json .}}", "{{range .Mounts}}{{.Source}}{{end}}", "{{}}", "{x}", "${x}"]) {
    assert.deepEqual(commandParams(text), [], text);
    assert.equal(fillCommand(text, {}), text);
  }
});

test("the connection fills its parameters, in Turkish too", () => {
  const params = commandParams("ssh {{kullan\u0131c\u0131}}@{{HOST}} -p {{port=2222}} {{ip}} {{x=1}}");
  assert.deepEqual(
    params.map((p) => startValue(p, host)),
    ["root", "192.0.2.5", "22", "192.0.2.5", "1"],
  );
  assert.deepEqual(
    params.map((p) => startValue(p, null)),
    ["", "", "2222", "", "1"],
  );
});

test("values are put in as typed, but never add a line", () => {
  const text = "docker logs --tail {{lines=50}} {{container}}";
  assert.deepEqual(missingParams(text, { container: " " }), ["container"]);
  assert.deepEqual(missingParams(text, { container: "web" }), []);
  assert.equal(fillCommand(text, { container: "web", lines: "" }), "docker logs --tail 50 web");
  assert.equal(fillCommand(text, { container: "web\r\nrm -rf /\u001b[8m", lines: "5" }), "docker logs --tail 5 webrm -rf /[8m");
  // `$&` and the like are no replacement patterns, and a value is not read again.
  assert.equal(fillCommand("echo {{a}} {{b}}", { a: "$&{{b}}", b: "2" }), "echo $&{{b}} 2");
});

test("the preview hides secrets and shows what is missing", () => {
  const text = "login {{user}} {{parola}} {{\u015fifre=}} {{db_password=x}}";
  assert.deepEqual(
    commandParams(text).map((p) => p.secret),
    [false, true, true, true],
  );
  for (const name of ["passwort", "contraseña", "motdepasse", "senha"]) assert.ok(commandParams(`x {{${name}}}`)[0].secret, name);
  for (const name of ["benutzer", "usuario", "utilisateur", "usuário"]) assert.equal(commandParams(`x {{${name}}}`)[0].from, "user", name);
  const shown = fillCommand(text, { parola: "gizli" }, true);
  assert.ok(!shown.includes("gizli") && !shown.endsWith("x"));
  assert.ok(shown.startsWith("login {{user}} \u2022\u2022"));
  assert.equal(commandParams("{{passive}} {{pinned}} {{compass}}").some((p) => p.secret), false);
});

test("a command is copied as it would run; without a value or with a secret it is not", () => {
  const host = { host: "10.0.0.5", user: "root", port: "2222" };
  assert.equal(copyText("df -h", null), "df -h");
  assert.equal(copyText("tail -n {{lines=50}} x", null), "tail -n 50 x");
  assert.equal(copyText("tail -n {{lines=50}} x", null, { lines: "9" }), "tail -n 9 x");
  assert.equal(copyText("ping {{host}}", host), "ping 10.0.0.5");
  assert.equal(copyText("ping {{host}}", null), null, "nothing is known about the host");
  assert.equal(copyText("docker logs {{container}}", host), null);
  assert.equal(copyText("docker logs {{container}}", host, { container: "web" }), "docker logs web");
  assert.equal(copyText("mysql -p{{password}}", host, { password: "x" }), null);
  assert.equal(copyText("mysql -p{{password=y}}", host), null);
});

test("a list shows what a PowerShell command does, not how it is started", () => {
  assert.equal(listText('powershell -NoProfile -Command "Get-Volume"'), "Get-Volume");
  for (const command of ["ipconfig /all", 'powershell -File "x.ps1"', 'powershell -NoProfile -Command "a" -b "c"']) assert.equal(listText(command), command);
});

test("shell characters in values are noticed", () => {
  assert.equal(hasShellCharacters({ a: "web-1", b: "/var/log/x.log" }), false);
  assert.equal(hasShellCharacters({ a: "web; reboot" }), true);
});

test("dangerous commands are found", () => {
  const risky = [
    "rm -rf /tmp/x",
    "sudo rm file",
    "r\"m\" -rf /",
    "\\rm x",
    "mkfs.ext4 /dev/sdb1",
    "dd if=/dev/zero of=/dev/sda",
    "sudo reboot",
    "systemctl --now disable docker",
    "sudo systemctl restart nginx",
    "docker rm -f web",
    "docker system prune -a",
    "docker compose -f a.yml down",
    "docker-compose restart",
    "qm stop 100",
    "ceph osd out 3",
    "zpool destroy tank",
    "vim-cmd vmsvc/power.off 12",
    "esxcli vm process kill --type=soft --world-id=1",
    "cluster stop",
    "acli vm.off web1",
    "psql -c \"DROP TABLE x\"",
    "psql -c 'delete from users'",
    "display version\nsystem-view\nundo vlan 10",
    "reload",
    "conf t",
    "write erase",
    "request system reboot",
    "execute reboot",
    "execute factoryreset",
    "config system interface",
    "curl -s http://192.0.2.1/x | sudo bash",
    "find /var -name '*.log' -delete",
    "no page\nno vlan 10",
    "no paging-something",
    "configure terminal\nno page",
    // MikroTik, Check Point, Windows, Kubernetes, iDRAC, databases
    "/system reboot",
    "/system reset-configuration",
    "/ip firewall filter remove 3",
    "/interface disable ether1",
    "/interface/disable ether1",
    "cpstop",
    "fw unloadlocal",
    "clusterXL_admin down",
    "powershell -Command \"Restart-Computer\"",
    "Stop-Service MSSQLSERVER",
    "Remove-Item C:\\temp -Recurse",
    "kubectl delete pod web-1",
    "kubectl -n shop rollout restart deployment/web",
    "kubectl drain node1",
    "kubectl scale deployment web --replicas=0",
    "racadm serveraction powerdown",
    "racadm racreset",
    "redis-cli flushall",
    "redis-cli shutdown",
    "mongosh --eval 'db.dropDatabase()'",
    "ipmitool chassis power off",
    "ipmitool sel clear",
    "sqlcmd -Q \"backup log x with truncate_only; shutdown\"",
  ];
  for (const text of risky) assert.ok(riskyPart(text), text);
  const fine = [
    "docker ps -a",
    "docker run --rm -it alpine",
    "docker system df",
    "systemctl status nginx",
    "ceph osd tree",
    "show running-config interface Gi1/0/1",
    "terminal length 0",
    "set cli pager off",
    "cluster status | grep -v UP",
    "ls /srv/farm",
    "get system status",
    "select state from pg_stat_activity",
    "no page",
    "no paging",
  ];
  for (const text of fine) assert.equal(riskyPart(text), null, text);
  assert.equal(riskyPart("echo a && rm -rf /srv"), "rm -rf");
});

test("groups find their hosts by whole words and numbers", () => {
  const words = defaultWords("Proxmox / Ceph");
  for (const text of ["pve01", "ANK-PVE-3", "Proxmox / ist", "SSH-2.0-x pbs2"]) assert.ok(groupFits(words, text), text);
  for (const text of ["approve", "pvex", "sunucu"]) assert.ok(!groupFits(words, text), text);
  assert.ok(groupFits(defaultWords("Huawei"), "sw-kat2 SSH-2.0-HUAWEI-1.5"));
  assert.ok(!groupFits(defaultWords("PostgreSQL"), "pgadmin"));
  // A group with a name of its own: its words.
  assert.deepEqual(defaultWords("LC cihazlar\u0131"), ["lc", "cihazlari"]);
  assert.ok(matchesWord(["lc", "0123"], "LC"));
  // Two words in one entry are both needed.
  assert.ok(matchesWord(["lc", "ank"], "lc-ank"));
  assert.ok(!matchesWord(["lc", "ist"], "lc-ank"));
  assert.deepEqual(defaultWords(""), []);
  // The title of a device type means that type alone, not every type that shares a word with it.
  assert.deepEqual(defaultWords("Cisco ASA"), DEVICE_KINDS.find((k) => k.id === "asa")?.words);
  for (const kind of DEVICE_KINDS) assert.deepEqual(defaultWords(kind.title), kind.words, kind.title);
  assert.ok(groupFits(defaultWords("Windows Server"), "dc1 SSH-2.0-OpenSSH_for_Windows_9.5"));
  assert.ok(groupFits(defaultWords("MikroTik RouterOS"), "SSH-2.0-ROSSSH"));
});

test("matching groups come first, commands without a group last", () => {
  const cmd = (group: string, name: string, command = "x") => ({ id: `${group}${name}`, name, command, description: null, group, risky: false });
  const list = [cmd("", "a"), cmd("Cisco", "b"), cmd("Docker", "logs", "docker logs"), cmd("Linux", "d")];
  const names = (text: string, query = "", groups: { name: string; words: string[] }[] = []) =>
    commandSections(list, groups, text, query).map((s) => `${s.fits ? "+" : ""}${s.group}`);
  assert.deepEqual(names("linux01"), ["+Linux", "Cisco", "Docker", ""]);
  assert.deepEqual(names("LC-12", "", [{ name: "Docker", words: ["lc"] }]), ["+Docker", "Cisco", "Linux", ""]);
  assert.deepEqual(names("", "LOGS docker"), ["Docker"]);
  assert.deepEqual(names("", "logs cisco"), []);
});

test("the ready-made commands only read", () => {
  const { packs, params } = JSON.parse(readFileSync(new URL("../src/data/commandPacks.json", import.meta.url), "utf8"));
  assert.deepEqual(packs.map((p: { kind: string }) => p.kind).sort(), DEVICE_KINDS.map((k) => k.id).sort());
  for (const pack of packs) {
    const seen = new Set<string>();
    for (const c of pack.commands) {
      const label = `${pack.kind}: ${c.command}`;
      assert.ok(c.en && c.tr && c.command.trim() === c.command && !c.command.includes("\n"), label);
      assert.ok(!c.note || (c.note.en && c.note.tr), label);
      assert.equal(riskyPart(c.command), null, label);
      assert.ok(!seen.has(c.en) && !seen.has(c.tr) && !seen.has(c.command), label);
      seen.add(c.en).add(c.tr).add(c.command);
      for (const p of commandParams(c.command)) assert.ok(params[p.name]?.en && params[p.name]?.tr, `${label}: ${p.name}`);
    }
  }
});

test("a list becomes commands; a # line names the next one", () => {
  const list = "# S\u00fcr\u00fcm\nshow version\n\nshow interfaces terse | no-more\r\n#\n  # Alarmlar  \n   show chassis alarms  \n# kalan ad";
  assert.deepEqual(parseCommandList(list), [
    { name: "S\u00fcr\u00fcm", command: "show version" },
    { name: "show interfaces terse | no-more", command: "show interfaces terse | no-more" },
    { name: "Alarmlar", command: "show chassis alarms" },
  ]);
  assert.deepEqual(parseCommandList(" \n# yaln\u0131z ad\n"), []);
  // A name has to fit into the list.
  assert.equal(parseCommandList("x".repeat(300))[0].name.length, 120);
  assert.equal(parseCommandList("x".repeat(300))[0].command.length, 300);
});

test("a pager that waits for a key is seen, a prompt is not", () => {
  for (const line of ["---(more)---", "---(more 45%)---", " --More-- ", "--More--(12%)", "  ---- More ----", "<--- More --->", "lines 1-23", "lines 1-23/90 43%", "(END)", "-- MORE --, next page: Space, next line: Enter, quit: Control-C", "-- MORE --, next page: Space, next line: Enter, quit: q", "--More-- (q) quit (u) pageup (/) search (n) repeat", "Press <SPACE> to continue or <Q> to quit:", "More? [next screen <sp>, next line <cr>, filter pattern </>, quit </q>]", "-- [Q quit|D dump|down]", "-- [Q quit|D dump|up|down]", "Press any key to continue", "Press any key to continue..."])
    assert.equal(waitsForKey(line, false), true, line);
  for (const line of ["", "ops@sw1> ", "ops@sw1> show version", "root@pve01:~# more dosya", "<HUAWEI>", "sw1#", ":", "# -- more notes --", "read more", "echo Press any key to continue", "[admin@MikroTik] >", "More?"])
    assert.equal(waitsForKey(line, false), false, line);
  // `less` shows only a colon, on a screen of its own.
  assert.equal(waitsForKey(":", true), true);
  assert.equal(waitsForKey("~", true), false);
});

test("a command file only adds what is not here yet", () => {
  const command = (id: string, group: string, text: string) => ({ id, name: text, command: text, description: null, group, risky: false });
  const library = { commands: [command("1", "Cisco", "show version")], groups: [] };
  const file = {
    commands: [command("a", "Cisco", "show version"), command("b", "Cisco", "show clock"), command("c", "Saha", "show version"), command("d", "Saha", "show version")],
    groups: [
      { name: "Cisco", words: ["theirs"] },
      { name: "Saha", words: ["lc"] },
    ],
  };
  const added = newFromFile(file, library);
  assert.deepEqual(added.commands.map((c) => c.id), ["b", "c"]);
  assert.deepEqual(added.groups.map((g) => g.name), ["Saha"], "the words of an existing group stay");
  const all = { commands: [...library.commands, ...added.commands], groups: added.groups };
  assert.deepEqual(newFromFile(file, all), { commands: [], groups: [] });
});
