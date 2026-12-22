import assert from "node:assert/strict";
import { test } from "node:test";
import { filterDomains, loginName, parseDomainNames } from "../src/domains.ts";

test("domain names can be separated in several ways", () => {
  assert.deepEqual(parseDomainNames(" FIRMA, firma.local;sube.local  x "), ["FIRMA", "firma.local", "sube.local", "x"]);
  assert.deepEqual(parseDomainNames(" , "), []);
});

test("the search looks at every name and the user", () => {
  const list = [
    { id: "2", names: ["SUBE", "sube.local"], username: "admin" },
    { id: "1", names: ["FIRMA", "firma.local"], username: "svc-rdp" },
  ];
  const ids = (query: string) => filterDomains(list, query).map((e) => e.id);
  assert.deepEqual(ids(""), ["1", "2"]);
  assert.deepEqual(ids("sube.LOCAL"), ["2"]);
  assert.deepEqual(ids("svc"), ["1"]);
  assert.deepEqual(ids("yok"), []);
});

test("the login name shows the domain once", () => {
  const login = (username: string | null, domain: string | null) => loginName({ username, domain, source: null, miss: null });
  assert.equal(login("svc", "FIRMA"), "FIRMA\\svc");
  assert.equal(login("svc@firma.local", "FIRMA"), "svc@firma.local");
  assert.equal(login("svc", null), "svc");
  assert.equal(login(null, "FIRMA"), "");
});
