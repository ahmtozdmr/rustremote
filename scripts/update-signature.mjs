#!/usr/bin/env node
// Signs the files of a release, so that the app installs only what the holder
// of the private key has released. See docs/releasing.md.
//
//   node scripts/update-signature.mjs new-key [key file]
//   node scripts/update-signature.mjs sign <folder> [key file]
//
// The key file is rustremote-update.key in your user folder if you name none.
// `sign` takes the key from the variable UPDATE_SIGNING_KEY if that is set.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign } from "node:crypto";
import { appendFileSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const list = process.env.UPDATE_KEYS_FILE ?? join(dirname(fileURLToPath(import.meta.url)), "..", "packaging", "signing", "update-keys.txt");
const known = () => readFileSync(list, "utf8").split(/\r?\n/).filter((line) => line && !line.startsWith("#"));
/** The 32 bytes of the key, without the header in front of them. */
const publicPart = (key) => createPublicKey(key).export({ type: "spki", format: "der" }).subarray(-32).toString("base64");

function fail(text) {
  console.error(`update-signature: ${text}`);
  process.exit(1);
}

const [command, ...rest] = process.argv.slice(2);
const keyFile = (name) => name ?? join(homedir(), "rustremote-update.key");

if (command === "new-key") {
  const file = keyFile(rest[0]);
  if (existsSync(file)) fail(`${file} exists already`);
  const { privateKey } = generateKeyPairSync("ed25519");
  writeFileSync(file, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600, flag: "wx" });
  appendFileSync(list, `${publicPart(privateKey)}\n`);
  console.log(`Private key: ${file}`);
  console.log("Keep a copy of it away from this computer and show it to nobody.");
  console.log(`Public key added to ${list}: commit this file.`);
} else if (command === "sign" && rest[0]) {
  const [folder, name] = rest;
  const pem = process.env.UPDATE_SIGNING_KEY || (existsSync(keyFile(name)) ? readFileSync(keyFile(name), "utf8") : fail(`${keyFile(name)} is missing`));
  const key = createPrivateKey(pem);
  if (!known().includes(publicPart(key))) fail(`this key is not in ${list}; the app would refuse the files`);
  const files = readdirSync(folder).filter((file) => /^RustRemote.*\.(exe|zip|deb|msi)$/.test(file)).sort();
  const versions = new Set(files.map((file) => /[_-](\d+\.\d+\.\d+)[_-]/.exec(file)?.[1]));
  const [version] = versions;
  if (versions.size !== 1 || !version) fail(`${folder} must hold the files of exactly one version`);
  for (const needed of [`RustRemote_${version}_x64-setup.exe`, `RustRemote-Portable-${version}-x64.zip`]) {
    if (!files.includes(needed)) fail(`${needed} is missing`);
  }
  const lines = files.map((file) => {
    const sha = createHash("sha256").update(readFileSync(join(folder, file))).digest("hex");
    // The same text as `signed_text` in crates/core/src/update.rs.
    const signature = sign(null, Buffer.from(`rustremote-update-v1\n${file}\n${sha}\n`), key);
    return `${signature.toString("base64")}  ${file}\n`;
  });
  const out = join(folder, `RustRemote_${version}_signatures.txt`);
  writeFileSync(out, lines.join(""));
  console.log(`${files.length} files signed: ${out}`);
} else {
  fail("use `new-key [key file]` or `sign <folder> [key file]`");
}
