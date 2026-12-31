import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { brokenIp, findMaker, hostsAt, isThisComputer, macForms, macNote, readAddress } from "../src/address.ts";

test("a MAC address is read in every way of writing", () => {
  for (const text of ["aa:bb:cc:dd:ee:ff", "AA-BB-CC-DD-EE-FF", "aabb.ccdd.eeff", "aabb-ccdd-eeff", "aabb:ccdd:eeff", "aabbccddeeff", "aabbcc-ddeeff", " aabb-ccdd-eeff, ", "a:b:c:d:e:f"]) {
    const found = readAddress(text);
    assert.equal(found?.kind, "mac", text);
  }
  assert.deepEqual(readAddress("AABB.CCDD.EEFF"), { kind: "mac", mac: "aabbccddeeff" });
  assert.deepEqual(readAddress("0:1b:17:0:1:2"), { kind: "mac", mac: "001b17000102" });
});

test("numbers, times and words are no MAC address", () => {
  for (const text of ["202612240505", "aabb.ccdd", "12:34:56", "feedbeef", "aa:bb-cc:dd:ee:ff", "gabb.ccdd.eeff", "deadbeefcafe1", "2001:db8::1:2:3"]) assert.notEqual(readAddress(text)?.kind, "mac", text);
});

test("each way of writing can be copied", () => {
  assert.deepEqual(macForms("001b1700a0ff"), ["00:1b:17:00:a0:ff", "001b.1700.a0ff", "001b-1700-a0ff", "00-1B-17-00-A0-FF", "001b1700a0ff"]);
});

test("IP addresses with a mask, a prefix or a port", () => {
  assert.deepEqual(readAddress("10.20.4.17"), { kind: "ip", ip: "10.20.4.17", port: null, network: null });
  assert.deepEqual(readAddress("(10.20.4.17)"), { kind: "ip", ip: "10.20.4.17", port: null, network: null });
  assert.deepEqual(readAddress("10.20.4.17:443"), { kind: "ip", ip: "10.20.4.17", port: 443, network: null });
  assert.deepEqual(readAddress("10.20.4.17/22"), { kind: "ip", ip: "10.20.4.17", port: null, network: "10.20.4.17/22" });
  assert.deepEqual(readAddress("10.20.4.17 255.255.252.0"), { kind: "ip", ip: "10.20.4.17", port: null, network: "10.20.4.17 255.255.252.0" });
  assert.deepEqual(readAddress("2001:db8::17/64"), { kind: "ip", ip: "2001:db8::17", port: null, network: "2001:db8::17/64" });
  for (const text of ["10.20.4", "10.20.4.300", "1.2.3.4.5", "10.20.4.17 up", "10.20.4.17:99999", "a 10.20.4.17 b", "", "::"]) assert.equal(readAddress(text), null, text);
});

test("the maker is the longest prefix in the list", () => {
  const list = "Big Maker\t001B17,70B3D5\nSmall Maker\t70B3D5123\nMiddle\t70B3D51\n";
  assert.equal(findMaker(list, "001b17aabbcc"), "Big Maker");
  assert.equal(findMaker(list, "70b3d5123456"), "Small Maker");
  assert.equal(findMaker(list, "70b3d51ff456"), "Middle");
  assert.equal(findMaker(list, "70b3d5fff456"), "Big Maker");
  assert.equal(findMaker(list, "aaaaaa000000"), null);
});

test("the list in the program knows the makers in use", () => {
  const list = readFileSync(new URL("../src/data/oui.txt", import.meta.url), "utf8");
  assert.match(findMaker(list, "001b17000102") ?? "", /Palo Alto/);
  assert.match(findMaker(list, "00090f000102") ?? "", /Fortinet/);
  assert.match(findMaker(list, "001882000102") ?? "", /HUAWEI/);
});

test("addresses that belong to no maker are named", () => {
  assert.equal(macNote("ffffffffffff"), "broadcast");
  assert.equal(macNote("01005e000001"), "multicast");
  assert.equal(macNote("da0a1b2c3d4e"), "local");
  assert.equal(macNote("001b17000102"), null);
});

test("hosts of the list with this address", () => {
  const node = (id: string, host: string | null, isFolder = false) => ({ id, host, isFolder }) as never;
  const nodes = [node("a", "10.20.4.17"), node("b", "10.20.4.170"), node("c", "https://10.20.4.17:8443/ui"), node("d", null, true), node("e", "2001:DB8:0::17")];
  assert.deepEqual(hostsAt(nodes, "10.20.4.17").map((n) => n.id), ["a", "c"]);
  assert.deepEqual(hostsAt(nodes, "2001:db8::17").map((n) => n.id), ["e"]);
});

test("this computer and the network are told apart", () => {
  for (const here of ["127.0.0.1", "127.8.0.1", "localhost", "LOCALHOST", "::1", "[::1]", " 127.0.0.1 "]) assert.ok(isThisComputer(here), here);
  for (const away of ["192.0.2.5", "10.0.0.1", "0.0.0.0", "fe80::1", "srv", "localhost.example.org", "127.0.0.1.example.org", ""]) assert.ok(!isThisComputer(away), away);
});

test("a mistyped IP address is told from a host name", () => {
  // The same examples as in address.rs.
  for (const bad of ["10.8.0.298", " 256.1.1.1 ", "10.8.0", "10.8.0.5.1", "10.8.0.", "10..0.5", "10,8,0,5", "10.8.0. 5", "10.8.0.298:22", "https://10.8.0.298:8443/x", "https://admin@10.8.0.298", "2001:db8::g", "2001:db8::1::2", "[2001:db8::g]:22"]) assert.equal(brokenIp(bad), true, bad);
  for (const good of ["", "10.8.0.29", " 10.8.0.29 ", "0.0.0.0", "10.8.0.29:22", "https://10.8.0.29:8443/a.b?x=1.2", "2001:db8::1", "::1", "[2001:db8::1]:22", "fe80::1%eth0", "::ffff:10.0.0.1", "srv", "srv-01.example.com", "10.8.0.298.example.com", "3com.example", "1e100.net", "https://fw.example.com:4443/login", "COM3", "/dev/ttyUSB0"]) assert.equal(brokenIp(good), false, good);
});
