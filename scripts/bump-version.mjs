#!/usr/bin/env node
// Bump the patch version for a new build and write it everywhere the version
// lives, so every installer/portable package gets its own version and file
// name and the app shows it (start page, lock screen, Settings > General).
//
//   node scripts/bump-version.mjs          -> 0.1.4 becomes 0.1.5
//   node scripts/bump-version.mjs 0.2.0    -> set an explicit version
//   node scripts/bump-version.mjs 0.3.0-beta.1  -> a beta; without a number the next one
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const conf = join(root, "src-tauri", "tauri.conf.json");
const current = JSON.parse(readFileSync(conf, "utf8")).version;

// The app knows no other form (crates/core/src/update.rs).
const semver = /^(\d+)\.(\d+)\.(\d+)(?:-beta\.([1-9]\d*))?$/;
let next = process.argv[2];
if (next) {
  if (!semver.test(next)) throw new Error(`invalid version "${next}" (expected X.Y.Z or X.Y.Z-beta.N)`);
} else {
  const m = semver.exec(current);
  if (!m) throw new Error(`cannot bump "${current}"`);
  // Windows allows at most 65535 in a version field.
  if (Number(m[3]) >= 65535) throw new Error("patch number exhausted; pass a new X.Y.0 version");
  next = m[4] ? `${m[1]}.${m[2]}.${m[3]}-beta.${Number(m[4]) + 1}` : `${m[1]}.${m[2]}.${Number(m[3]) + 1}`;
}

/** Replace the first match of `pattern` in `file`, keeping everything else byte for byte. */
function replaceIn(file, pattern, replacement) {
  const path = join(root, file);
  const text = readFileSync(path, "utf8");
  if (!pattern.test(text)) throw new Error(`version not found in ${file}`);
  writeFileSync(path, text.replace(pattern, replacement));
}

replaceIn("src-tauri/tauri.conf.json", /("version"\s*:\s*")[^"]+(")/, `$1${next}$2`);
replaceIn("package.json", /("version"\s*:\s*")[^"]+(")/, `$1${next}$2`);
replaceIn("ui/package.json", /("version"\s*:\s*")[^"]+(")/, `$1${next}$2`);
// [workspace.package] version shared by every crate.
replaceIn("Cargo.toml", /(\[workspace\.package\][^[]*?\nversion\s*=\s*")[^"]+(")/, `$1${next}$2`);
// Cargo writes the lock file only when it builds; the release build uses --locked.
const lock = join(root, "Cargo.lock");
writeFileSync(
  lock,
  readFileSync(lock, "utf8").replace(/(\[\[package\]\]\r?\nname = "rustremote-[^"]+"\r?\nversion = ")[^"]+(")/g, `$1${next}$2`),
);

console.log(`RustRemote version: ${current} -> ${next}`);
