import assert from "node:assert/strict";
import { test } from "node:test";
import type { NetNeighbour, NetPort, NetTables, Tree, TreeNode } from "../src/api.ts";
import { findPlaces, gaps, macText, netKinds, nodeOf, portFits, portRows, readQuery, type DeviceRead } from "../src/netTables.ts";

const port = (name: string, more: Partial<NetPort> = {}): NetPort => ({ name, logical: false, enabled: true, up: true, status: "up", vlan: "", speed: "", description: "", group: null, errors: [], note: "", ...more });
const neighbour = (at: string, device: string, more: Partial<NetNeighbour> = {}): NetNeighbour => ({ port: at, device, chassis: "", remotePort: "", address: "", role: "unknown", ...more });
const PC = "001122334455";
const mac = (value: string, at: string, vlan = "10", own = false) => ({ mac: value, vlan, port: at, own });
const device = (id: string, tables: Partial<NetTables>, more: Partial<DeviceRead> = {}): DeviceRead => ({
  id,
  name: id,
  host: `10.0.0.${id.length}`,
  kind: "huawei",
  scope: "where",
  at: 0,
  report: {
    state: "done",
    truncated: false,
    question: null,
    error: null,
    device: id,
    ms: 1,
    tables: { ports: [], macs: [], arp: [], neighbours: [], answers: [{ part: "macs", command: "x", state: "read", rows: 1, unread: [], unreadTotal: 0, raw: "" }], ...tables },
  },
  ...more,
});

// firewall -- core (bundle Po1) -- floor -- PC, with a firewall that knows no neighbours.
const firewall = device("fw", { ports: [port("lan")], arp: [{ ip: "10.0.10.17", mac: PC, port: "lan", own: false }] });
const core = device("core", {
  ports: [port("Gi1/0/1", { group: "Po1" }), port("Gi1/0/2", { group: "Po1" }), port("Po1", { description: "kat 3" }), port("Gi1/0/9")],
  macs: [mac(PC, "Po1"), mac("aa0000000001", "Po1"), mac("aa0000000002", "Po1")],
  neighbours: [neighbour("Gi1/0/1", "FLOOR.example.com", { remotePort: "GigabitEthernet0/0/24" })],
});
const floor = device("floor", {
  ports: [port("GE0/0/4", { description: "oda 12", speed: "1000" }), port("GE0/0/24")],
  macs: [mac(PC, "GE0/0/4"), mac("aa0000000001", "GE0/0/24")],
});

test("the place is the port that is no link, and the way there is known", () => {
  const { places, arp } = findPlaces({ kind: "ip", ip: "10.0.10.17" }, [firewall, core, floor]);
  assert.equal(arp[0]!.read.id, "fw");
  const [place] = places;
  assert.equal(place!.verdict, "sure");
  assert.deepEqual([place!.best!.read.id, place!.best!.port, place!.best!.description, place!.best!.others], ["floor", "GE0/0/4", "oda 12", 0]);
  assert.deepEqual(place!.path.map((s) => `${s.read.id} ${s.port}`), ["core Po1", "floor GE0/0/4"]);
  assert.deepEqual(place!.ips, ["10.0.10.17"]);
  assert.equal(place!.sightings[1]!.link!.id, "floor");
});

test("a link is known when only the other side names it", () => {
  // Seen from the floor, the core is behind GE0/0/24 although the floor lists no neighbours.
  const { places } = findPlaces({ kind: "mac", mac: "aa0000000001" }, [core, floor]);
  assert.equal(places[0]!.verdict, "lost");
  assert.ok(places[0]!.sightings.every((s) => s.link));
});

test("a switch that was not read is named, not passed over", () => {
  const upper = device("upper", { ports: [port("Gi1")], macs: [mac(PC, "Gi1")], neighbours: [neighbour("Gi1", "unread", { role: "network" })] });
  const { places } = findPlaces({ kind: "mac", mac: PC }, [upper]);
  assert.deepEqual([places[0]!.verdict, places[0]!.best!.neighbours[0]!.device], ["behind", "unread"]);
  // A telephone or an access point is no reason to doubt the port.
  const phone = device("phone", { ports: [port("Gi1")], macs: [mac(PC, "Gi1")], neighbours: [neighbour("Gi1", "SIP", { role: "phone" })] });
  assert.equal(findPlaces({ kind: "mac", mac: PC }, [phone]).places[0]!.verdict, "sure");
});

test("without neighbours the port with the fewest addresses is only likely", () => {
  const bare = { ...core, report: { ...core.report, tables: { ...core.report.tables!, neighbours: [] } } };
  const place = findPlaces({ kind: "mac", mac: PC }, [bare, floor]).places[0]!;
  assert.deepEqual([place.verdict, place.best!.read.id, place.sightings.length], ["likely", "floor", 2]);
});

test("links in a ring end", () => {
  const a = device("a", { macs: [mac(PC, "1")], ports: [port("1")], neighbours: [neighbour("1", "bb")] });
  const b = device("bb", { macs: [mac(PC, "2")], ports: [port("2")], neighbours: [neighbour("2", "a")] });
  assert.equal(findPlaces({ kind: "mac", mac: PC }, [a, b]).places[0]!.verdict, "lost");
});

test("two devices of one name are not mixed up, an address decides", () => {
  const x = device("x1", { ports: [port("9")], macs: [mac(PC, "9")] }, { name: "sw", host: "10.0.0.8", report: { ...floor.report, device: "sw", tables: { ...floor.report.tables!, ports: [port("9")], macs: [mac(PC, "9")], neighbours: [] } } });
  const y = { ...x, id: "y1", host: "10.0.0.9" };
  const top = (address: string) => device("top", { ports: [port("1")], macs: [mac(PC, "1")], neighbours: [neighbour("1", "sw", { address })] });
  const linkOf = (address: string) => findPlaces({ kind: "mac", mac: PC }, [top(address), x, y]).places[0]!.sightings.find((s) => s.read.id === "top")!.link;
  assert.equal(linkOf(""), null);
  assert.equal(linkOf("10.0.0.9")!.id, "y1");
});

test("an address of a device itself, and one nobody knows", () => {
  const own = device("sw", { macs: [mac(PC, "CPU", "10", true)] });
  assert.equal(findPlaces({ kind: "mac", mac: PC }, [own]).places[0]!.verdict, "own");
  assert.deepEqual(findPlaces({ kind: "ip", ip: "10.9.9.9" }, [firewall]).places, []);
  const none = findPlaces({ kind: "ip", ip: "10.0.10.17" }, [firewall]).places[0]!;
  assert.deepEqual([none.sightings.length, none.best], [0, null]);
});

test("what can be looked for", () => {
  assert.deepEqual(readQuery(" 10.0.10.17 "), { kind: "ip", ip: "10.0.10.17" });
  for (const text of ["00:11:22:33:44:55", "0011.2233.4455", "0011-2233-4455", "001122334455"]) assert.deepEqual(readQuery(text), { kind: "mac", mac: PC }, text);
  assert.deepEqual(readQuery("44:55"), { kind: "part", part: "4455" });
  for (const text of ["", "10.0.10", "10.0.10.", "10.0.10.300", "kat3", "12"]) assert.equal(readQuery(text), null, text);
  const node = { id: "n", name: "Yazici", isFolder: false, host: "10.0.10.17" } as TreeNode;
  assert.deepEqual(readQuery("yazici", [node]), { kind: "ip", ip: "10.0.10.17" });
  assert.equal(findPlaces({ kind: "part", part: "4455" }, [core, floor]).places[0]!.mac, PC);
  assert.equal(macText(PC), "00:11:22:33:44:55");
});

test("ports by what they are worth a look for", () => {
  const read = device("sw", {
    ports: [
      port("1", { errors: [["OutDiscards", 5]] }),
      port("2", { up: false }),
      port("3", { up: false, enabled: false }),
      port("4", { description: "x", errors: [["FCS-Err", 5]] }),
      port("Vlan10", { logical: true }),
    ],
    macs: [mac(PC, "1"), mac(PC, "1", "20")],
    neighbours: [neighbour("4", "ap", { role: "ap" })],
  });
  const rows = portRows(read);
  assert.equal(rows[0]!.macs, 1);
  const names = (filter: Parameters<typeof portFits>[1]) => rows.filter((r) => portFits(r, filter)).map((r) => r.name);
  assert.deepEqual([names("free"), names("errors"), names("plain"), names("off"), names("neighbours")], [["2"], ["4"], ["1"], ["3"], ["4"]]);
  assert.deepEqual(gaps(read), { refused: 0, cut: 0, unread: 0 });
});

test("kinds by name and by what was chosen before; neighbours in the tree", () => {
  const host = (id: string, name: string, address: string) => ({ id, name, host: address, isFolder: false, protocol: "ssh", parent: null, ownTags: [], tags: [], children: [] }) as unknown as TreeNode;
  const nodes = [host("a", "cisco-kat1", "10.0.0.1"), host("b", "n9k-dc", "10.0.0.2"), host("c", "aruba-cx-1", "10.0.0.3"), host("d", "aruba-2930", "10.0.0.4"), host("e", "depo", "10.0.0.5")];
  const tree = { roots: [], nodes } as unknown as Tree;
  assert.deepEqual([...netKinds(tree, nodes, new Map([["e", "arista"]])).values()].sort(), ["arista", "aruba", "arubacx", "cisco", "nexus"]);
  assert.equal(nodeOf(neighbour("1", "x", { address: "10.0.0.4" }), nodes, [])!.id, "d");
  assert.equal(nodeOf(neighbour("1", "DEPO.example.com"), nodes, [])!.id, "e");
  assert.equal(nodeOf(neighbour("1", "yok"), nodes, []), null);
});

test("a device's own address is found in the ARP table; an unknown address has no place", () => {
  const gateway = device("core", { arp: [{ ip: "10.0.10.1", mac: "00e0fc123456", port: "Vlanif10", own: true }] });
  const { places } = findPlaces({ kind: "ip", ip: "10.0.10.1" }, [gateway, floor]);
  assert.deepEqual([places[0]!.verdict, places[0]!.best!.read.id, places[0]!.best!.port, places[0]!.best!.vlans], ["own", "core", "Vlanif10", ["10"]]);
  assert.deepEqual(findPlaces({ kind: "mac", mac: "aaaaaaaaaaaa" }, [gateway, floor]).places, []);
});

test("the way starts at the gateway, not at any other switch that has seen the address", () => {
  const other = device("another", { ports: [port("Gi1")], macs: [mac(PC, "Gi1")], neighbours: [neighbour("Gi1", "core")] });
  const gateway = { ...core, report: { ...core.report, tables: { ...core.report.tables!, arp: [{ ip: "10.0.10.17", mac: PC, port: "Vlan10", own: false }] } } };
  const from = (reads: DeviceRead[]) => findPlaces({ kind: "mac", mac: PC }, reads).places[0]!.path.map((s) => s.read.id);
  assert.deepEqual(from([other, gateway, floor]), ["core", "floor"]);
  assert.deepEqual(from([other, core, floor]), ["another", "core", "floor"]);
  // Two that lead to the core: only what they share is the way.
  const third = { ...other, id: "third", name: "third", report: { ...other.report, device: "third" } };
  assert.deepEqual(from([other, third, core, floor]), ["core", "floor"]);
});
