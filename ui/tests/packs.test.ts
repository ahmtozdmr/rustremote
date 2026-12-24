import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { DEVICE_KINDS } from "../src/commands.ts";
import { CATEGORIES, findSame, packIsOn, packShown, withCategory, withPack, type PackChoices, type PackData } from "../src/packs.ts";

const data: PackData = JSON.parse(readFileSync(new URL("../src/data/commandPacks.json", import.meta.url), "utf8"));
const kind = (id: string) => DEVICE_KINDS.find((k) => k.id === id)!;
const on = (choices: PackChoices) => DEVICE_KINDS.filter((k) => packIsOn(choices, k)).map((k) => k.id);

test("every device type has a category; the common ones are on, Windows too", () => {
  for (const k of DEVICE_KINDS) assert.ok(CATEGORIES.includes(k.category), k.id);
  for (const id of ["proxmox", "docker", "linux", "postgres", "esxi", "nutanix", "huawei", "juniper", "cisco", "fortigate", "paloalto", "windows"]) assert.ok(on({}).includes(id), id);
  for (const id of ["arista", "arubacx", "procurve", "comware", "mikrotik", "mysql", "kubernetes"]) assert.ok(!on({}).includes(id), id);
});

test("a single choice counts before the category, the category before the default", () => {
  const database = withCategory({}, "network", false);
  assert.deepEqual(on(database).filter((id) => kind(id).category === "network"), []);
  assert.ok(on(database).includes("postgres"));
  assert.deepEqual(on(withPack(database, "huawei", true)).filter((id) => kind(id).category === "network"), ["huawei"]);
  // The whole category again: choices made before do not stay behind.
  const all = withCategory(withPack(database, "huawei", false), "network", true);
  assert.deepEqual(DEVICE_KINDS.filter((k) => k.category === "network" && !packIsOn(all, k)), []);
  assert.deepEqual(all, { network: true });
  assert.deepEqual(withCategory(withPack({}, "mysql", true), "network", false), { mysql: true, network: false }, "other categories stay");
});

test("a pack that is off by default shows up for its own host, one switched off does not", () => {
  assert.ok(!packShown({}, kind("arista"), false));
  assert.ok(packShown({}, kind("arista"), true));
  assert.ok(!packShown({ arista: false }, kind("arista"), true));
  assert.ok(!packShown({ network: false }, kind("arista"), true));
  assert.ok(packShown({ network: false, arista: true }, kind("arista"), false));
});

test("the comparison names real topics of network devices", () => {
  const used = new Map<string, Set<string>>();
  for (const pack of data.packs)
    for (const c of pack.commands)
      for (const topic of c.same ?? []) {
        assert.equal(kind(pack.kind).category, "network", c.command);
        assert.ok(data.topics[topic]?.en && data.topics[topic]?.tr, `${c.command}: ${topic}`);
        used.set(topic, (used.get(topic) ?? new Set()).add(pack.kind));
      }
  for (const topic of Object.keys(data.topics)) assert.ok((used.get(topic)?.size ?? 0) >= 2, topic);
});

test("a command finds its counterparts, also when it is shortened as on the device", () => {
  const topics = (query: string) => findSame(data, query).topics;
  for (const query of ["show ip arp", "sh ip arp", "sh arp", "display arp", "DISPLAY ARP", "show ip arp vlan 10", "/ip arp print", "arp", "arp tablosu", "ARP table"]) assert.deepEqual(topics(query), ["arp"], query);
  for (const query of ["sh ip int br", "display ip int brief"]) assert.ok(topics(query).includes("ipinterfaces"), query);
  for (const query of ["sh int status", "show interfaces status"]) assert.deepEqual(topics(query), ["ports"], query);
  for (const query of ["sh int gi1/0/1", "show interfaces {{aray\u00fcz}}", "display interface GE1/0/1"]) assert.ok(topics(query).includes("interface"), query);
  assert.deepEqual(topics("show mac-address-table"), ["mac"]);
  assert.deepEqual(topics("sh cdp nei"), ["neighbours"]);
  assert.deepEqual(topics("etherchannel"), ["lag"]);
  assert.deepEqual(topics("fdb"), ["mac"]);
  // On some devices `show version` also has the serial number; that is not what was asked.
  assert.deepEqual(topics("sh ver"), ["version"]);
  assert.deepEqual(topics("show system resources"), ["cpu", "memory"]);
  // Still being typed: everything that fits so far.
  assert.ok(topics("show ip").length > 3);
});

test("a maker in the search is not part of the command", () => {
  const found = findSame(data, "huawei show ip arp");
  assert.deepEqual(found.topics, ["arp"]);
  assert.deepEqual(found.makers, ["huawei"]);
  assert.deepEqual(findSame(data, "arp arista"), { topics: ["arp"], makers: ["arista"] });
  assert.deepEqual(findSame(data, "huawei").topics, [], "a maker alone is a search in the own commands");
});

test("other searches do not bring up the comparison", () => {
  for (const query of ["", " ", "sh", "show", "display", "ls", "docker logs", "df -h", "ceph osd tree", "disk", "yede"]) assert.deepEqual(findSame(data, query).topics, [], query);
});

test("Windows commands can be pasted into cmd and into PowerShell", () => {
  const commands = data.packs.find((p) => p.kind === "windows")!.commands;
  for (const { command } of commands) {
    const inner = /^powershell -NoProfile -Command "([^"]*)"$/.exec(command)?.[1];
    // `$x` is filled in by the PowerShell it is pasted into, `%x%` only by cmd.
    if (inner !== undefined) assert.doesNotMatch(inner, /[$%]/, command);
    // A program of its own: nothing that one of the two would read differently.
    else assert.doesNotMatch(command.replace(/\{\{[^}]*\}\}/g, "x"), /[$%|&;<>@{}()`']/, command);
  }
  for (const word of ["ping", "tracert", "nslookup", "Test-NetConnection", "Get-Service", "Get-Volume", "Get-WinEvent", "Get-HotFix"]) assert.ok(commands.some((c) => c.command.includes(word)), word);
});
