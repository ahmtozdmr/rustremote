#!/usr/bin/env node
// Copies the packages of a GitHub release into one folder.
//
//   node scripts/release-packages.mjs packages
//
// Which installers belong to it comes from tauri.conf.json: versions before
// 0.3.0 have MSI files as well, later ones only the setup file. Fails when one
// of them was not built.
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const output = process.argv[2];
if (!output) {
  console.error("release-packages: give the folder for the packages");
  process.exit(1);
}

const { version, bundle } = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"));
const files = [`nsis/RustRemote_${version}_x64-setup.exe`, `portable/RustRemote-Portable-${version}-x64.zip`];
if (bundle.targets.includes("msi")) {
  for (const language of [bundle.windows?.wix?.language ?? "en-US"].flat()) {
    files.push(`msi/RustRemote_${version}_x64_${language}.msi`);
  }
}

const paths = files.map((file) => join(root, "target", "release", "bundle", file));
const missing = paths.filter((path) => !existsSync(path));
if (missing.length) {
  console.error(`release-packages: not built: ${missing.join(", ")}`);
  process.exit(1);
}
mkdirSync(output, { recursive: true });
for (const path of paths) {
  copyFileSync(path, join(output, basename(path)));
  console.log(`${createHash("sha256").update(readFileSync(path)).digest("hex")}  ${basename(path)}`);
}
