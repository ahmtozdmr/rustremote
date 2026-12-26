import assert from "node:assert/strict";
import { test } from "node:test";
import { parseQuick, readQuick } from "../src/quickConnect.ts";

const parts = (raw: string) => {
  const p = parseQuick(raw);
  return p && [p.protocol, p.user, p.host, p.port];
};

test("address forms", () => {
  assert.deepEqual(parts("10.0.0.5"), [undefined, undefined, "10.0.0.5", undefined]);
  assert.deepEqual(parts(" root@srv-1:2222 "), [undefined, "root", "srv-1", 2222]);
  assert.deepEqual(parts("rdp://FIRMA\\ahmet@srv-1"), ["rdp", "FIRMA\\ahmet", "srv-1", undefined]);
  assert.deepEqual(parts("ssh://root@[fe80::1]:22"), ["ssh", "root", "[fe80::1]", 22]);
  assert.deepEqual(parts("https://srv-1/a@b"), ["web", undefined, "https://srv-1/a@b", undefined]);
  for (const bad of ["", "a b", "root@", "srv:abc"]) assert.equal(parts(bad), null, bad);
});

test("a domain login in the address keeps its own @", () => {
  assert.deepEqual(parts("ahmet@firma.local@10.0.0.5:3390"), [undefined, "ahmet@firma.local", "10.0.0.5", 3390]);
});

test("the user name has a field of its own", () => {
  assert.deepEqual(readQuick("10.0.0.5", " ahmet@firma.local "), { protocol: undefined, user: "ahmet@firma.local", host: "10.0.0.5", port: undefined });
  assert.equal(readQuick("root@10.0.0.5", "")?.user, "root");
  assert.equal(readQuick("root@10.0.0.5", "admin")?.user, "admin");
  assert.equal(readQuick("10.0.0.5", " ")?.user, undefined);
  assert.equal(readQuick("", "ahmet@firma.local"), null);
});
