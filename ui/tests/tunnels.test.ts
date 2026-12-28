import assert from "node:assert/strict";
import { test } from "node:test";
import { localAddress, readPort, suggestPort, targetAddress, tunnelName } from "../src/tunnels.ts";

test("the suggested port is recognisable and free", () => {
  assert.equal(suggestPort(5432, []), 15432);
  assert.equal(suggestPort(5432, [{ local_port: 15432 }, { local_port: 15433 }]), 15434);
  assert.equal(suggestPort(55535, []), 65535);
  // Too high for the offset.
  assert.equal(suggestPort(60000, []), 60000);
  assert.equal(suggestPort(65535, [{ local_port: 65535 }]), 65535);
});

test("only real ports are taken", () => {
  assert.deepEqual(["443", " 22 ", "65535"].map(readPort), [443, 22, 65535]);
  for (const text of ["", "0", "65536", "-1", "80a", "1e3", "123456"]) assert.equal(readPort(text), null, text);
});

test("addresses can be copied into other programs", () => {
  const tunnel = { id: "1", name: "", via: "2", host: "fd00::7", port: 443, local_port: 10443 };
  assert.equal(localAddress(tunnel), "127.0.0.1:10443");
  assert.equal(targetAddress(tunnel), "[fd00::7]:443");
  assert.equal(tunnelName(tunnel), "[fd00::7]:443");
  assert.equal(tunnelName({ ...tunnel, name: "Panel" }), "Panel");
});
