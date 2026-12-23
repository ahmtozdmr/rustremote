import assert from "node:assert/strict";
import { test } from "node:test";
import { readFolder, uploadFolder, type FolderTarget } from "../src/folderUpload.ts";

type Kids = Record<string, unknown>;

function fileEntry(name: string, size: number, broken = false) {
  return {
    name, isFile: true, isDirectory: false,
    file: (ok: (f: unknown) => void, fail: (e: unknown) => void) => (broken ? fail(new Error("locked")) : ok({ name, size })),
  };
}

/** Folder as browsers give it: at most 100 entries per read. */
function folder(name: string, kids: unknown[]) {
  return {
    name, isFile: false, isDirectory: true,
    createReader() {
      let at = 0;
      return {
        readEntries(ok: (list: unknown[]) => void) {
          const part = kids.slice(at, at + 100);
          at += 100;
          setTimeout(() => ok(part), 0);
        },
      };
    },
  };
}

const read = (entry: unknown, signal = new AbortController().signal) => readFolder(entry as FileSystemDirectoryEntry, signal);

/** Server with folders and files; `deny` lists paths that cannot be written. */
function server(there: Kids = {}, deny: string[] = []) {
  const items = new Map<string, unknown>(Object.entries(there));
  const asked: number[] = [];
  let busy = 0;
  const seen = { most: 0 };
  const target: FolderTarget = {
    async ensureDir(path) {
      if (deny.includes(path)) throw new Error("denied");
      if (items.has(path)) return false;
      items.set(path, "dir");
      return true;
    },
    async fileNames(path) {
      return [...items].filter(([p, v]) => v !== "dir" && p.slice(0, p.lastIndexOf("/")) === path).map(([p]) => p.slice(path.length + 1));
    },
    async mayOverwrite(names) {
      asked.push(names.length);
      return false;
    },
    async send(file, dir, onProgress) {
      busy++;
      seen.most = Math.max(seen.most, busy);
      await new Promise((r) => setTimeout(r, 1));
      busy--;
      if (deny.includes(`${dir}/${file.name}`)) throw new Error("denied");
      onProgress(file.size);
      items.set(`${dir}/${file.name}`, file.size);
    },
  };
  return { items, asked, seen, target };
}

const go = (tree: Awaited<ReturnType<typeof read>>, target: FolderTarget, signal = new AbortController().signal, report = () => {}) =>
  uploadFolder(tree, "/srv", target, report, signal);

test("every file and folder arrives, empty folders and more than 100 entries too", async () => {
  const many = Array.from({ length: 250 }, (_, i) => fileEntry(`f${i}`, 1));
  const tree = await read(folder("site", [folder("empty", []), folder("a", [folder("b", many)]), fileEntry("index", 5)]));
  const { items, asked, seen, target } = server();
  const reports: { transferred: number; files: { done: number; total: number } }[] = [];
  const result = await uploadFolder(tree, "/srv", target, (p) => reports.push(structuredClone(p)), new AbortController().signal);
  assert.equal(items.get("/srv/site/empty"), "dir");
  assert.equal(items.get("/srv/site/a/b/f249"), 1);
  assert.equal(items.get("/srv/site/index"), 5);
  assert.deepEqual({ sent: result.sent, bytes: result.bytes, failed: result.failed }, { sent: 251, bytes: 255, failed: 0 });
  assert.deepEqual(reports.at(-1), { transferred: 255, total: 255, files: { done: 251, total: 251 } });
  assert.deepEqual(asked, []);
  assert.ok(seen.most > 1 && seen.most <= 4);
});

test("existing files are asked about once and stay when the answer is no", async () => {
  const tree = await read(folder("site", [fileEntry("old1", 9), fileEntry("old2", 9), fileEntry("new", 3)]));
  const { items, asked, target } = server({ "/srv/site": "dir", "/srv/site/old1": 1, "/srv/site/old2": 1 });
  const result = await go(tree, target);
  assert.deepEqual(asked, [2]);
  assert.equal(items.get("/srv/site/old1"), 1);
  assert.equal(items.get("/srv/site/new"), 3);
  assert.deepEqual({ sent: result.sent, skipped: result.skipped, bytes: result.bytes }, { sent: 1, skipped: 2, bytes: 3 });
});

test("one bad file or folder does not stop the others, and is reported", async () => {
  const tree = await read(folder("site", [
    fileEntry("locked", 1, true), fileEntry("denied", 1), folder("no", [fileEntry("x", 1), folder("deep", [fileEntry("y", 1)])]), fileEntry("good", 1),
  ]));
  const { items, target } = server({}, ["/srv/site/denied", "/srv/site/no"]);
  const result = await go(tree, target);
  assert.equal(items.get("/srv/site/good"), 1);
  assert.equal(items.has("/srv/site/no/deep"), false);
  assert.equal(result.failed, 5);
  assert.equal(result.sent, 1);
  assert.equal(result.first?.path, "site/locked");
});

test("a lost connection stops the upload instead of failing file by file", async () => {
  const tree = await read(folder("site", Array.from({ length: 500 }, (_, i) => fileEntry(`f${i}`, 1))));
  const { target } = server();
  let calls = 0;
  const result = await go(tree, { ...target, send: () => (calls++, Promise.reject(new Error("gone"))) });
  assert.ok(calls < 20, String(calls));
  assert.equal(result.failed, 500);
});

test("cancelling ends with an abort and starts no further file", async () => {
  const stop = new AbortController();
  const tree = await read(folder("site", Array.from({ length: 50 }, (_, i) => fileEntry(`f${i}`, 1))));
  const { target } = server();
  let calls = 0;
  const work = go(tree, { ...target, send: async () => { if (++calls === 6) stop.abort(); stop.signal.throwIfAborted(); } }, stop.signal);
  await assert.rejects(work, { name: "AbortError" });
  assert.ok(calls <= 9, String(calls));
});

test("the folder itself cannot be made: the reason is thrown", async () => {
  const { target } = server({}, ["/srv/site"]);
  await assert.rejects(go(await read(folder("site", [fileEntry("a", 1)])), target), /denied/);
});
