import assert from "node:assert/strict";
import { test } from "node:test";
import { fileNameOf, generate, keyOf, nameColumn, parsePasted, SAMPLE, toTable } from "../src/configTemplate.ts";

const table = (text: string) => toTable(parsePasted(text));

test("the sample gives one text per device, with the default for the empty cell", () => {
  const { configs } = generate(SAMPLE.text, table(SAMPLE.table));
  assert.deepEqual(configs.map((c) => c.name), ["SW-KAT1", "SW-KAT2"]);
  assert.match(configs[0]!.text!, /interface Vlan20\n ip address 10\.20\.4\.11 255\.255\.255\.0/);
  assert.match(configs[1]!.text!, /interface Vlan10\n/);
});

test("a row with a gap gives no text, the others do", () => {
  const { configs } = generate("hostname {{ad}}\nip {{ip}}", table("ad\tip\nA\t10.0.0.1\nB\t"));
  assert.equal(configs[0]!.text, "hostname A\nip 10.0.0.1");
  assert.equal(configs[1]!.text, null);
  assert.deepEqual(configs[1]!.problems, [{ kind: "missing", names: ["ip"] }]);
});

test("a variable without a column stops every row", () => {
  const result = generate("{{ad}} {{gw}}", table("ad\nA"));
  assert.deepEqual(result.noColumn, ["gw"]);
  assert.equal(result.configs[0]!.text, null);
});

test("dates and hidden line breaks are not taken over", () => {
  const { configs } = generate("{{ad}} {{port}}", { columns: ["ad", "port"], rows: [["A", null], ["B", "1\nreload"]] });
  assert.deepEqual(configs.map((c) => [c.text, c.problems[0]!.kind]), [[null, "unreadable"], [null, "control"]]);
});

test("titles match without case, spaces and Turkish letters", () => {
  assert.equal(keyOf("Y\u00f6netim IP"), keyOf("yonetim_ip"));
  assert.equal(generate("{{yonetim_ip}}", table("Cihaz\tY\u00f6netim IP\nA\t1.1.1.1")).configs[0]!.text, "1.1.1.1");
});

test("a broken variable is reported and gives no text", () => {
  const result = generate("a {{ad}} {{ip", table("ad\nA"));
  assert.match(result.broken!, /^\{\{ip/);
  assert.equal(result.configs[0]!.text, null);
});

test("values that look like variables stay as they are", () => {
  assert.equal(generate("{{ad}}", table("ad\n{{x}}")).configs[0]!.text, "{{x}}");
});

test("copied rows are noticed, shared gateways are not", () => {
  const result = generate("{{ad}}", table("ad\tip\tgw\nA\t10.0.0.1\t10.0.0.254\nB\t10.0.0.1\t10.0.0.254"));
  assert.deepEqual(result.repeated, [{ column: "ip", value: "10.0.0.1", rows: [1, 2] }]);
  assert.deepEqual(result.unused, ["ip", "gw"]);
});

test("pasted cells: tabs, semicolons, quotes and line breaks inside quotes", () => {
  assert.deepEqual(parsePasted('a\tb\r\n1\t"x ""y""\nz"\r\n'), [["a", "b"], ["1", 'x "y"\nz']]);
  assert.deepEqual(parsePasted("a;b\n1;2,5"), [["a", "b"], ["1", "2,5"]]);
  assert.deepEqual(parsePasted(""), []);
});

test("empty rows and columns are left out", () => {
  assert.deepEqual(table("\t\t\nad\t\tip\nA\t\t1\n\t\t\n"), { columns: ["ad", "ip"], rows: [["A", "1"]] });
});

test("the device name comes from the usual column", () => {
  assert.equal(nameColumn(["IP", "Hostname"]), 1);
  assert.equal(nameColumn(["IP", "VLAN"]), 0);
});

test("file names are safe on Windows", () => {
  assert.equal(fileNameOf("Gi1/0/1: a?"), "Gi1-0-1- a-");
  assert.equal(fileNameOf("con"), "_con");
  assert.equal(fileNameOf("..\\x. "), "..-x");
  assert.equal(fileNameOf(" "), "_");
});
