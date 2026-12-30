import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const src = join(dirname(fileURLToPath(import.meta.url)), "../src");
const text = (path: string) => readFileSync(path, "utf8");

/** The files a page is made of, except those of which it only takes types. */
function filesOf(page: string, seen = new Map<string, string>()): Map<string, string> {
  if (seen.has(page)) return seen;
  const code = text(page);
  seen.set(page, code);
  const imports = [...code.matchAll(/^(?:import|export)\s+(?!type\b)(?:[^;"]*?\sfrom\s+)?"(\.[^"]+)"/gm), ...code.matchAll(/import\("(\.[^"]+)"\)/g)];
  for (const [, from] of imports) {
    const path = join(dirname(page), from);
    const found = [path, `${path}.ts`, `${path}.tsx`, join(path, "index.ts")].find((file) => /\.tsx?$/.test(file) && existsSync(file));
    if (found) filesOf(found, seen);
    else assert.match(from, /\.(css|svg|mp3|txt)(\?\w+)?$/);
  }
  return seen;
}

test("the window of a tab may call exactly what its page needs", () => {
  const files = filesOf(join(src, "tab.tsx"));
  const api = text(join(src, "api.ts"));
  const command = (name: string) => {
    const at = api.search(new RegExp(`^  ${name}:`, "m"));
    const found = at < 0 ? null : api.slice(at).match(/invoke(?:<.*?>)?\(\s*"(\w+)"/s);
    assert.ok(found, name);
    return found[1];
  };
  const used = new Set<string>();
  for (const [file, code] of files) if (!file.endsWith("api.ts")) for (const [, name] of code.matchAll(/\bapi\.(\w+)/g)) used.add(command(name));
  // In shared files, but not for this page: fields of the host form and copying a code.
  for (const other of ["secret_copy", "serial_ports", "ssh_agent_keys"]) assert.ok(used.delete(other), other);

  const rust = text(join(src, "../../src-tauri/src/window_access.rs"));
  const list = rust.match(/const TAB: &\[&str\] = &\[(.*?)\];/s);
  assert.ok(list);
  const allowed = [...list[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(allowed, [...used].sort());
});
