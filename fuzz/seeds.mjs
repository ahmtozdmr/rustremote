// Writes the examples of the unit tests to fuzz/corpus as a start for the search:
// without them it hardly gets past the first line of a format.
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const fuzz = dirname(fileURLToPath(import.meta.url));
const crates = join(fuzz, "..", "crates");

/** Raw strings and the longer ordinary ones of a Rust file. */
function texts(file) {
  const code = readFileSync(join(crates, file), "utf8");
  const raw = [...code.matchAll(/r#"(.*?)"#/gs)].map((m) => m[1]);
  const plain = [...code.matchAll(/"((?:[^"\\]|\\.){25,})"/gs)].map((m) =>
    m[1].replace(/\\\r?\n\s*/g, "").replace(/\\([nrt"\\])/g, (_, c) => ({ n: "\n", r: "\r", t: "\t" })[c] ?? c));
  return [...raw, ...plain];
}

/** `kinds`: how many device types the first byte chooses from, 0 without one. */
function write(target, files, kinds) {
  const folder = join(fuzz, "corpus", target);
  mkdirSync(folder, { recursive: true });
  let n = 0;
  for (const text of files.flatMap(texts)) {
    for (let kind = 0; kind < Math.max(kinds, 1); kind++) {
      const first = kinds ? Buffer.from([kind]) : Buffer.alloc(0);
      writeFileSync(join(folder, `seed-${n++}`), Buffer.concat([first, Buffer.from(text)]));
    }
  }
  console.log(`${target}: ${n}`);
}

write("csv", ["importer/src/csv.rs"], 0);
write("mremoteng", ["importer/src/mremoteng.rs"], 0);
write("tables", ["core/src/net_tables/tests.rs"], 10);
write("devices", ["core/src/device_state.rs", "core/src/device_inventory.rs", "core/src/policy_lookup.rs"], 5);

const data = join(crates, "importer", "tests", "data");
const excel = join(fuzz, "corpus", "excel");
mkdirSync(excel, { recursive: true });
for (const name of readdirSync(data)) copyFileSync(join(data, name), join(excel, name));
