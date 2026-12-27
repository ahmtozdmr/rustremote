// UI consistency checks: `npm --prefix ui run check`.
// - English and Turkish have the same keys, every language has the same {placeholders}
// - the other languages: texts that are missing (the app shows them in English)
//   or older than the English text are listed; with `--release` they are errors.
//   `npm --prefix ui run check -- --accept` after translating them: remembers
//   the English texts as translated.
// - every key used in the code exists
// - no Turkish text is left in the components (comments aside)
// - no effect returns the result of a scroll call (a promise in newer browsers)
// - the library versions in Settings > About match the lockfiles
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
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
// `{n|file|files}` needs `n` like `{n}`; a language may do without the plural.
// Without the examples of `command.params_help`, whose double braces hold translated names.
const params = (text) => [...new Set([...text.replace(/\{\{[^{}]*\}\}/g, "").matchAll(/\{(\w+)(?:\|[^{}|]*\|[^{}|]*)?\}/g)].map((m) => m[1]))].sort().join();
const base = dicts["en.ts"];
const COMPLETE = ["en.ts", "tr.ts"];
const others = LANGS.filter((file) => !COMPLETE.includes(file));
const RELEASE = process.argv.includes("--release");
const open = [];
for (const [file, dict] of Object.entries(dicts)) {
  for (const [k, text] of base) {
    if (!dict.has(k)) (COMPLETE.includes(file) ? problems : open).push(`${file}: missing key ${k}`);
    else if (params(dict.get(k)) !== params(text)) problems.push(`${file}: placeholders differ in ${k}`);
    else if (/\{\w+\|(?![^{}|]*\|[^{}|]*\})/.test(dict.get(k))) problems.push(`${file}: broken plural in ${k}`);
  }
  for (const k of dict.keys()) if (!base.has(k)) problems.push(`en.ts: missing key ${k} (in ${file})`);
}

// Ready-made commands: names, notes and topics by their English text.
const packs = JSON.parse(read("src/data/commandPacks.json"));
const packTexts = new Set();
JSON.stringify(packs, (_, v) => {
  if (v && typeof v.en === "string") packTexts.add(v.en);
  return v;
});
for (const file of others) {
  const name = `src/data/packs.${file.replace(".ts", ".json")}`;
  if (!existsSync(join(ui, name))) {
    open.push(`${name}: missing`);
    continue;
  }
  const texts = JSON.parse(read(name));
  for (const text of packTexts) if (!(text in texts)) open.push(`${name}: missing "${text}"`);
  for (const text of Object.keys(texts)) if (!packTexts.has(text)) problems.push(`${name}: not in commandPacks.json: "${text}"`);
  for (const { en } of Object.values(packs.params))
    if (en in texts && !/^\p{L}+$/u.test(texts[en])) problems.push(`${name}: a parameter is one word: "${texts[en]}"`);
}

// The English texts that the other languages were translated from.
const SOURCE = "scripts/i18n-source.json";
const hash = (text) => createHash("sha256").update(text).digest("hex").slice(0, 8);
if (process.argv.includes("--accept")) {
  const lines = [...base].map(([k, text]) => `  ${JSON.stringify(k)}: "${hash(text)}"`);
  writeFileSync(join(ui, SOURCE), `{\n${lines.join(",\n")}\n}\n`);
}
if (others.length > 0) {
  const source = JSON.parse(read(SOURCE));
  for (const [k, text] of base) {
    if (source[k] && source[k] !== hash(text)) open.push(`${others.join(", ")}: the English text of ${k} has changed`);
  }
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

if (open.length > 0) {
  const text = `${open.join("\n")}\n${open.length} texts to translate, see "Languages" in docs/releasing.md`;
  if (RELEASE) problems.push(text);
  else console.warn(text);
}
if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`ui check ok: ${base.size} keys in ${LANGS.length} languages, ${sources.length} source files`);
