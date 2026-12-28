#!/usr/bin/env node
// Sends a package to the Microsoft Store with Microsoft's `msstore` tool.
//
//   node scripts/store-submit.mjs check 0.2.6
//       only checks packaging/msix/whats-new.md
//   node scripts/store-submit.mjs draft 0.2.6 RustRemote_1.2.6.0_x64.msix
//       uploads the package, but leaves the submission as a draft in Partner Center
//   node scripts/store-submit.mjs submit 0.2.6 RustRemote_1.2.6.0_x64.msix
//       also hands it in for certification
//
// `--replace-draft` discards a draft that is already in Partner Center.
// Without it the script stops there, because `msstore publish` would delete it.
// `msstore reconfigure` must have run before. See docs/microsoft-store.md.
import { spawnSync } from "node:child_process";
import { appendFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const PRODUCT = "9PJ9T9NL17GG";
const MAX_TEXT = 1500;
const root = join(dirname(fileURLToPath(import.meta.url)), "..");

const args = process.argv.slice(2);
const replaceDraft = args.includes("--replace-draft");
const [mode, tag = "", msix] = args.filter((a) => a !== "--replace-draft");
const version = tag.replace(/^v/, "");

function fail(message) {
  console.error(`store-submit: ${message}`);
  process.exit(1);
}

/** Runs msstore and returns its stdout. That is never printed: it contains the upload address. */
function msstore(step, ...params) {
  console.log(`==> ${step}`);
  const run = spawnSync("msstore", params, {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (run.error) fail(`msstore did not start: ${run.error.message}`);
  if (run.status !== 0) fail(`"${step}" failed (msstore ended with ${run.status}); see the lines above`);
  return run.stdout;
}

function msstoreJson(step, ...params) {
  const out = msstore(step, ...params);
  try {
    return JSON.parse(out);
  } catch {
    return fail(`"${step}" did not return JSON`);
  }
}

/** The texts of a version: Map of language code -> text. */
function whatsNew() {
  const file = "packaging/msix/whats-new.md";
  const sections = readFileSync(join(root, file), "utf8").replace(/\r\n/g, "\n").split(/^## /m).slice(1);
  const section = sections.find((s) => s.split(/\s/, 1)[0] === version);
  if (!section) fail(`${file} has no section "## ${version}"`);
  const texts = new Map();
  for (const part of section.split(/^### /m).slice(1)) {
    const end = part.indexOf("\n");
    const language = part.slice(0, end).trim().toLowerCase();
    const text = part.slice(end + 1).trim();
    if (!text) fail(`${file}: ${version} has no text for ${language}`);
    if (text.length > MAX_TEXT) fail(`${file}: the ${language} text has ${text.length} characters, the Store allows ${MAX_TEXT}`);
    texts.set(language, text);
  }
  if (!texts.size) fail(`${file}: ${version} has no language (expected "### en-us")`);
  return texts;
}

/** The text for a listing: the same code, or else the same language ("tr" and "tr-tr"). */
function textFor(texts, listing) {
  const code = listing.toLowerCase();
  const language = code.split("-", 1)[0];
  return texts.get(code) ?? [...texts].find(([key]) => key.split("-", 1)[0] === language)?.[1];
}

if (!["check", "draft", "submit"].includes(mode)) fail("the first argument must be check, draft or submit");
if (/-beta\./.test(version)) fail(`${version} is a beta; the Store gets stable versions only`);
if (!/^\d+\.\d+\.\d+$/.test(version)) fail(`"${tag}" is not a version (expected X.Y.Z or vX.Y.Z)`);
const texts = whatsNew();
if (mode === "check") {
  console.log(`Store texts of ${version}: ${[...texts.keys()].join(", ")}`);
  process.exit(0);
}

const [major, minor, patch] = version.split(".").map(Number);
const expected = `RustRemote_${major + 1}.${minor}.${patch}.0_x64.msix`;
if (!msix || !existsSync(msix)) fail(`package not found: ${msix ?? "(no path given)"}`);
if (basename(msix) !== expected) fail(`the package of ${version} must be ${expected}, not ${basename(msix)}`);

// Read-only checks first, so that a problem stops before anything is changed.
const app = msstoreJson("Look up the app", "apps", "get", PRODUCT);
if (!app.LastPublishedApplicationSubmission?.Id) fail("the app has no published submission yet");
const current = msstoreJson("Read the current submission", "submission", "get", PRODUCT);
if (app.PendingApplicationSubmission?.Id) {
  if (!["PendingCommit", "CommitFailed"].includes(current.Status)) {
    fail(`a submission is already on its way (${current.Status}); wait until it is finished or cancel it in Partner Center`);
  }
  if (!replaceDraft) {
    fail("Partner Center has an unfinished submission. Finish or delete it there, or run again and choose to discard it");
  }
}
const languages = Object.keys(current.Listings ?? {});
const missing = languages.filter((language) => !textFor(texts, language));
if (!languages.length) fail("the submission has no Store listing");
if (missing.length) fail(`packaging/msix/whats-new.md: ${version} has no text for the listing ${missing.join(", ")}`);

msstore("Create the submission and upload the package", "publish", msix, "--appId", PRODUCT, "--noCommit", "--uploadTimeout", "600");

const draft = msstoreJson("Read the new submission", "submission", "get", PRODUCT);
if (draft.Status !== "PendingCommit" || draft.Id === app.LastPublishedApplicationSubmission.Id) {
  fail(`expected a new draft, found submission ${draft.Id} (${draft.Status})`);
}
for (const [language, listing] of Object.entries(draft.Listings)) {
  listing.BaseListing.ReleaseNotes = textFor(texts, language);
}
const dir = mkdtempSync(join(tmpdir(), "rustremote-store-"));
let updated;
try {
  const payload = join(dir, "submission.json");
  writeFileSync(payload, JSON.stringify(draft), { mode: 0o600 });
  updated = msstoreJson("Set the text of \"What's new\"", "submission", "updateMetadata", PRODUCT, "--payload", payload);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
for (const [language, listing] of Object.entries(updated.Listings ?? {})) {
  if (!listing.BaseListing?.ReleaseNotes) fail(`the Store did not take the text for ${language}`);
}
if (!updated.ApplicationPackages?.some((p) => p.FileName === expected && p.FileStatus === "PendingUpload")) {
  fail(`the draft does not contain ${expected}`);
}

if (mode === "submit") {
  msstore("Hand in the submission", "submission", "publish", PRODUCT);
  // Ends when Microsoft has accepted the files; the certification goes on for hours or days.
  msstore("Wait until the files are accepted", "submission", "poll", PRODUCT);
}

const page = `https://partner.microsoft.com/dashboard/products/${PRODUCT}/overview`;
const result =
  mode === "submit"
    ? `RustRemote ${version} was handed in to the Microsoft Store and is now in certification: ${page}`
    : `RustRemote ${version} is a draft in Partner Center. Look at it and press "Submit for certification": ${page}`;
console.log(result);
if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${result}\n`);
