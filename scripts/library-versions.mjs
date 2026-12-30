#!/usr/bin/env node
// Keeps the library versions named in the README files true.
//
//   node scripts/library-versions.mjs          -> write the current versions
//   node scripts/library-versions.mjs --check  -> only compare, fails on a difference
//
// A version is written as a link with the number in the text and in the address:
//   [russh 0.67.1](https://crates.io/crates/russh/0.67.1)
//   [xterm.js 6.0.0](https://www.npmjs.com/package/@xterm/xterm/v/6.0.0)
// The numbers come from Cargo.lock and ui/package-lock.json. The words around
// them, for example about an audit, are for a person to check.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (file) => readFileSync(join(root, file), "utf8");
const check = process.argv.includes("--check");

const packages = read("Cargo.lock").replace(/\r\n/g, "\n").split("[[package]]\n").slice(1).map((text) => ({
  name: /^name = "(.+)"$/m.exec(text)[1],
  version: /^version = "(.+)"$/m.exec(text)[1],
  needs: [...text.matchAll(/^ "([^"]+)",$/gm)].map((m) => m[1]),
}));
const npm = JSON.parse(read("ui/package-lock.json")).packages;

function fail(text) {
  console.error(`library-versions: ${text}`);
  process.exit(1);
}

/** Version of a Rust library. Of several, the one our own code uses. */
function crate(name) {
  const found = packages.filter((p) => p.name === name).map((p) => p.version);
  if (found.length < 2) return found[0];
  const own = packages.filter((p) => p.name.startsWith("rustremote-")).flatMap((p) => p.needs);
  const used = found.filter((version) => own.includes(`${name} ${version}`));
  if (used.length !== 1) fail(`${name} is there in the versions ${found.join(", ")}; the README can name only one`);
  return used[0];
}

const link = /\[([^\]\n]+) [^\]\s]+\]\((https:\/\/crates\.io\/crates\/([\w-]+)\/|https:\/\/www\.npmjs\.com\/package\/((?:@[\w-]+\/)?[\w.-]+)\/v\/)[^)\s]+\)/g;
const lists = [];
const old = [];
for (const file of ["README.md", "README.tr.md"]) {
  const names = new Set();
  const before = read(file);
  const after = before.replace(link, (whole, label, address, rust, js) => {
    const name = rust ?? js;
    const version = rust ? crate(rust) : npm[`node_modules/${js}`]?.version;
    if (!version) fail(`${file} names ${name}, which the app no longer uses`);
    names.add(name);
    const now = `[${label} ${version}](${address}${version})`;
    if (now !== whole) old.push(`${file}: ${whole.slice(1, whole.indexOf("]"))} -> ${version}`);
    return now;
  });
  if (!names.size) fail(`${file} names no library versions`);
  lists.push([...names].sort().join(", "));
  if (!check && after !== before) writeFileSync(join(root, file), after);
}
if (lists[0] !== lists[1]) fail(`the README files name different libraries:\n  ${lists[0]}\n  ${lists[1]}`);
if (check && old.length) fail(`out of date, run node scripts/library-versions.mjs and read the texts beside them:\n  ${old.join("\n  ")}`);
console.log(old.length ? `Updated:\n  ${old.join("\n  ")}` : `Library versions in the README files are current (${lists[0]})`);
