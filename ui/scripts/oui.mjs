// Builds ui/src/data/oui.txt, the makers of network cards by the start of their
// MAC address, from the public lists of the IEEE:
//   node ui/scripts/oui.mjs oui.csv mam.csv oui36.csv
// The files are at https://standards-oui.ieee.org (oui, oui28 and oui36) and in
// Debian's package ieee-data. The IEEE does not restrict their distribution.
// One line per maker: name, tab, prefixes of 6, 7 or 9 digits.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** Rows of a CSV file with quoted fields. */
function rows(text) {
  const out = [];
  let row = [];
  for (const [, quoted, plain, end] of text.matchAll(/(?:"((?:[^"]|"")*)"|([^,\r\n]*))(,|\r?\n|$)/g)) {
    row.push(quoted?.replaceAll('""', '"') ?? plain);
    if (end === ",") continue;
    if (row.length > 1) out.push(row);
    row = [];
  }
  return out;
}

const LEGAL = /[\s,]+(co\.?,?\s*,?\s*ltd|company|limited|corporation|corp|incorporated|inc|ltd|llc|gmbh(\s*&\s*co\.?\s*kg)?|ag|b\.?v|s\.?a\.?s?|s\.?r\.?l|s\.?p\.?a|pty|pte|oyj?|a\/s|ab|kg|as|co|sdn\.?\s*bhd|private|pvt)\.?$/i;
function short(name) {
  let text = name.replace(/\s+/g, " ").trim();
  for (let next; (next = text.replace(LEGAL, "")) !== text && next.length > 1; ) text = next;
  return text.replace(/[\s,]+$/, "");
}

const makers = new Map();
for (const file of process.argv.slice(2)) {
  for (const [registry, prefix, name] of rows(readFileSync(file, "utf8"))) {
    if (!/^MA-[LMS]$/.test(registry) || !/^[0-9A-F]{6,9}$/i.test(prefix) || /^(private|ieee registration authority)$/i.test(name.trim())) continue;
    const key = short(name);
    makers.set(key, [...(makers.get(key) ?? []), prefix.toUpperCase()]);
  }
}
if (makers.size < 1000) throw new Error("these are not the lists of the IEEE");
const out = join(dirname(fileURLToPath(import.meta.url)), "../src/data/oui.txt");
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, [...makers].sort(([a], [b]) => (a < b ? -1 : 1)).map(([name, list]) => `${name}\t${[...new Set(list)].sort().join(",")}\n`).join(""));
console.log(`${makers.size} makers in ${out}`);
