#!/usr/bin/env node
// Text of a GitHub release, taken from CHANGELOG.md.
//
//   node scripts/release-notes.mjs 0.2.5            -> print it
//   node scripts/release-notes.mjs v0.2.5 notes.md  -> write it to a file
//
// Fails when the version of the app is another one or the changelog has no
// text for it, so a forgotten step stops the release.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const [tag = "", output] = process.argv.slice(2);
const version = tag.replace(/^v/, "");

function fail(message) {
  console.error(`release-notes: ${message}`);
  process.exit(1);
}

if (!/^\d+\.\d+\.\d+$/.test(version)) fail(`"${tag}" is not a version (expected X.Y.Z or vX.Y.Z)`);

const app = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8")).version;
if (app !== version) fail(`the app is version ${app}, not ${version}; run: node scripts/bump-version.mjs ${version}`);

const sections = readFileSync(join(root, "CHANGELOG.md"), "utf8").replace(/\r\n/g, "\n").split(/^## /m).slice(1);
const section = sections.find((s) => s.split(/\s/, 1)[0] === version);
if (!section) fail(`CHANGELOG.md has no section "## ${version}"`);

// Without the title line; the headings go up one level, as on earlier releases.
const text = section.slice(section.indexOf("\n") + 1).trim().replace(/^###/gm, "##");
if (!text) fail(`the section ${version} in CHANGELOG.md is empty`);

const notes = `${text}

## Which file should I download?
- Installer: RustRemote_${version}_x64_en-US.msi (Turkish installer: tr-TR)
- Portable, no installation: RustRemote-Portable-${version}-x64.zip
`;
if (output) writeFileSync(output, notes);
else process.stdout.write(notes);
