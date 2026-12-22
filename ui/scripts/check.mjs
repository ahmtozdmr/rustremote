// UI consistency checks: `npm --prefix ui run check`.
// - every language has the same keys and the same {placeholders}
// - every key used in the code exists
// - no Turkish text is left in the components (comments aside)
// - no effect returns the result of a scroll call (a promise in newer browsers)
// - the library versions in Settings > About match the lockfiles
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (...p) => readFileSync(join(ui, ...p), "utf8");
const problems = [];

// Dictionaries: one `"key": "text",` per line.
const LANGS = readdirSync(join(ui, "src/i18n")).filter((f) => f !== "index.ts");
const dicts = {};
for (const file of LANGS) {
  const dict = (dicts[file] = new Map());
  for (const [, key, text] of read("src/i18n", file).matchAll(/^\s*("(?:[^"\\]|\\.)+"):\s*("(?:[^"\\]|\\.)*"),?$/gm)) {
    const k = JSON.parse(key);
    if (dict.has(k)) problems.push(`${file}: duplicate key ${k}`);
    dict.set(k, JSON.parse(text));
  }
  if (dict.size === 0) problems.push(`${file}: no keys found`);
}
const params = (text) => [...new Set(text.match(/\{\w+\}/g) ?? [])].sort().join();
const base = dicts["en.ts"];
for (const [file, dict] of Object.entries(dicts)) {
  for (const [k, text] of base) {
    if (!dict.has(k)) problems.push(`${file}: missing key ${k}`);
    else if (params(dict.get(k)) !== params(text)) problems.push(`${file}: placeholders differ in ${k}`);
  }
  for (const k of dict.keys()) if (!base.has(k)) problems.push(`en.ts: missing key ${k} (in ${file})`);
}

// Code.
const sources = readdirSync(join(ui, "src"), { recursive: true })
  .map((f) => String(f).replaceAll("\\", "/"))
  .filter((f) => /\.tsx?$/.test(f) && !f.startsWith("i18n/"));
for (const file of sources) {
  const code = read("src", file)
    .replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "))
    .replace(/(^|\s)\/\/.*$/gm, "$1");
  for (const [, k] of code.matchAll(/\bt\(\s*"([^"]+)"/g)) if (!base.has(k)) problems.push(`${file}: unknown key ${k}`);
  for (const [, k] of code.matchAll(/(?:Key|key): "([a-z]+\.[\w.]+)"/g)) if (!base.has(k)) problems.push(`${file}: unknown key ${k}`);
  // t(cond ? "a.b" : "c.d")
  for (const [, args] of code.matchAll(/\bt\(([^()"]*\?[^()]*)\)/g))
    for (const [, k] of args.matchAll(/[?:]\s*"([^"]+)"/g)) if (!base.has(k)) problems.push(`${file}: unknown key ${k}`);
  if (/Effect\(\s*\(\) =>\s*[^{\s][^\n]*\.scroll\w*\(/.test(code)) problems.push(`${file}: an effect returns the promise of a scroll call; use braces`);
  code.split("\n").forEach((line, i) => {
    if (/[çğıöşüÇĞİÖŞÜ]/.test(line)) problems.push(`${file}:${i + 1}: untranslated text: ${line.trim().slice(0, 80)}`);
  });
}

// Library list.
const cargo = readFileSync(join(ui, "../Cargo.lock"), "utf8").replaceAll("\r\n", "\n");
const npm = JSON.parse(read("package-lock.json")).packages;
let lock = "";
for (const line of read("src/libraries.ts").split("\n")) {
  lock = /lock: "(\w+)"/.exec(line)?.[1] ?? lock;
  const m = /name: "([^"]+)", version: "([^"]+)"/.exec(line);
  if (!m) continue;
  const [, name, version] = m;
  const ok = lock === "npm" ? npm[`node_modules/${name}`]?.version === version : cargo.includes(`name = "${name}"\nversion = "${version}"\n`);
  if (!ok) problems.push(`libraries.ts: ${name} ${version} does not match the ${lock} lockfile`);
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`ui check ok: ${base.size} keys in ${LANGS.length} languages, ${sources.length} source files`);
