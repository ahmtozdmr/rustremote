import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { guessPage, guessWebPage, isKnownPage, PAGES, pageText } from "../src/management.ts";

test("the list is the one of the backend", () => {
  const rust = readFileSync(new URL("../../crates/core/src/management.rs", import.meta.url), "utf8");
  const pages = [...rust.matchAll(/^ {4}page\("(\w+)", (\d+), "([^"]*)"\),$/gm)];
  assert.deepEqual(PAGES.map((p) => p.id), pages.map(([, id]) => id));
  pages.forEach(([, , port, path], i) => assert.ok([`:${port}`, path.replace(/\/$/, "")].includes(PAGES[i].at)));
  assert.ok(isKnownPage("proxmox") && !isKnownPage("8443"));
  assert.equal(pageText("prism")?.label, "Nutanix Prism");
  assert.equal(pageText(":8443/admin"), null);
});

test("a page is guessed from whole words only", () => {
  const guess = (name: string, icon: string | null = null, tags: string[] = []) => guessPage({ name, icon, tags });
  assert.equal(guess("pve-01"), "proxmox");
  assert.equal(guess("ankara_PVE1"), "proxmox");
  assert.equal(guess("srv", "idrac"), "bmc");
  assert.equal(guess("srv", null, ["Proxmox"]), "proxmox");
  assert.equal(guess("esx03"), "vmware");
  assert.equal(guess("pdm-01", "proxmox"), "proxmox_datacenter");
  assert.equal(guess("web-01", "proxmox"), "proxmox");
  assert.equal(guess("pve-01", "vmware"), "vmware");
  for (const name of ["improve", "pilot", "web-01", "essex"]) assert.equal(guess(name), null, name);
});

test("the product behind a web host is also guessed from its address", () => {
  const guess = (host: string, name = "srv") => guessWebPage({ name, host, icon: null, tags: [] });
  assert.equal(guess("https://192.0.2.5/ui", "ankara vcenter"), "vmware");
  assert.equal(guess("https://vcenter01.example.com/ui"), "vmware");
  assert.equal(guess("192.0.2.9:9440"), "prism");
  assert.equal(guess("https://192.0.2.9:8006"), "proxmox");
  assert.equal(guess("https://pdm.example.com:8443"), "proxmox_datacenter");
  for (const host of ["https://wiki.vmware.example.com", "https://192.0.2.9", "http://", ""]) assert.equal(guess(host), null, host);
});
