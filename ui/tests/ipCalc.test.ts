import assert from "node:assert/strict";
import { test } from "node:test";
import { calcNetwork, calcRows, splitNetwork } from "../src/ipCalc.ts";

const rows = (text: string) => Object.fromEntries(calcRows(calcNetwork(text)!).map((r) => [r.key, r.value]));

test("a network by its prefix", () => {
  assert.deepEqual(rows("10.20.5.17/22"), {
    network: "10.20.4.0/22",
    mask: "255.255.252.0",
    wildcard: "0.0.3.255",
    range: "10.20.4.1 - 10.20.7.254",
    broadcast: "10.20.7.255",
    hosts: "1022",
    next: "10.20.8.0/22",
  });
});

test("a mask and a wildcard mask mean the same network", () => {
  for (const text of ["10.20.5.17 255.255.252.0", "10.20.5.17 0.0.3.255", "10.20.5.17/255.255.252.0", " 10.20.5.17 / 22 "]) assert.equal(rows(text).network, "10.20.4.0/22", text);
  assert.equal(rows("10.0.0.0 255.0.0.0").network, "10.0.0.0/8");
});

test("0.0.0.0 and 255.255.255.255 are read as masks, not as wildcards", () => {
  assert.equal(rows("10.1.2.3 255.255.255.255").network, "10.1.2.3/32");
  assert.equal(rows("0.0.0.0 0.0.0.0").network, "0.0.0.0/0");
});

test("small and whole networks", () => {
  assert.deepEqual([rows("10.0.0.5/31").range, rows("10.0.0.5/31").hosts, rows("10.0.0.5/31").broadcast], ["10.0.0.4 - 10.0.0.5", "2", undefined]);
  assert.deepEqual([rows("10.0.0.5/32").range, rows("10.0.0.5/32").hosts], ["10.0.0.5", "1"]);
  assert.deepEqual([rows("10.0.0.5/30").range, rows("10.0.0.5/30").hosts], ["10.0.0.5 - 10.0.0.6", "2"]);
  assert.equal(rows("0.0.0.0/0").next, undefined);
  assert.equal(rows("255.255.255.0/24").next, undefined);
});

test("IPv6", () => {
  assert.deepEqual(rows("2001:db8:0:12::17/64"), {
    network: "2001:db8:0:12::/64",
    range: "2001:db8:0:12:: - 2001:db8:0:12:ffff:ffff:ffff:ffff",
    hosts: "18446744073709551616",
    next: "2001:db8:0:13::/64",
  });
  assert.equal(rows("::ffff:10.0.0.1/128").network, "::ffff:a00:1/128");
  assert.equal(rows("1:0:0:2:0:0:0:3/128").network, "1:0:0:2::3/128");
});

test("what is no network", () => {
  for (const text of ["", "10.20.4.17", "10.20.4.17/33", "10.20.4.17/", "10.20.4.017/24", "10.20.4.17 255.0.255.0", "10.20.4/24", "2001:db8::/129", "1::2::3/64", "2001:db8:::1/64", "1:2:3:4:5:6:7/64", "12345::/16", "sw1/24"]) assert.equal(calcNetwork(text), null, text);
});

test("a network is split into smaller ones", () => {
  const net = calcNetwork("10.20.4.0/22")!;
  assert.deepEqual(splitNetwork(net, 24, 10), { networks: ["10.20.4.0/24", "10.20.5.0/24", "10.20.6.0/24", "10.20.7.0/24"], total: 4n });
  const many = splitNetwork(net, 30, 3)!;
  assert.deepEqual([many.networks.length, many.total], [3, 256n]);
  assert.equal(splitNetwork(net, 22, 10), null);
  assert.equal(splitNetwork(net, 33, 10), null);
});
