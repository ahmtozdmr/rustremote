import assert from "node:assert/strict";
import { test } from "node:test";
import type { FileEntry } from "../src/fileList.ts";
import { newMemory, readDropped, readTree, sendBatch, type Batch, type Target } from "../src/fileTransfer.ts";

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

const read = (entry: unknown, signal = new AbortController().signal) => readDropped([{ entry: entry as FileSystemEntry, file: null }], signal);

/** Server with folders and files; `deny` lists paths that cannot be written. */
function server(there: Kids = {}, deny: string[] = []) {
  const items = new Map<string, unknown>(Object.entries(there));
  const asked: number[] = [];
  let busy = 0;
  const seen = { most: 0 };
  const target: Target<unknown> = {
    at: (path) => (path ? `/srv/${path}` : "/srv"),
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
    async send(item, dir, onProgress) {
      busy++;
      seen.most = Math.max(seen.most, busy);
      await new Promise((r) => setTimeout(r, 1));
      busy--;
      if (deny.includes(`${dir}/${item.name}`)) throw new Error("denied");
      onProgress(item.size);
      items.set(`${dir}/${item.name}`, item.size);
    },
  };
  return { items, asked, seen, target };
}

const go = (tree: Batch<unknown>, target: Target<unknown>, signal = new AbortController().signal, report = () => {}) =>
  sendBatch(tree, target, report, signal);

test("every file and folder arrives, empty folders and more than 100 entries too", async () => {
  const many = Array.from({ length: 250 }, (_, i) => fileEntry(`f${i}`, 1));
  const tree = await read(folder("site", [folder("empty", []), folder("a", [folder("b", many)]), fileEntry("index", 5)]));
  const { items, asked, seen, target } = server();
  const reports: { transferred: number; files: { done: number; total: number } }[] = [];
  const result = await sendBatch(tree as Batch<unknown>, target, (p) => reports.push(structuredClone(p)), new AbortController().signal);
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

const DIR = 0o040755;
const FILE = 0o100644;
const row = (path: string, permissions: number, size = 0): FileEntry => ({
  name: path.slice(path.lastIndexOf("/") + 1), path, size, permissions, modified_unix: null,
  is_dir: (permissions & 0o170000) === 0o040000, is_symlink: (permissions & 0o170000) === 0o120000,
});

test("chosen files and folders are read by path; pipes and links to folders are left out", async () => {
  const link = 0o120777;
  const lists: Record<string, FileEntry[]> = {
    "/r/site": [row("/r/site/a", FILE, 3), row("/r/site/loop", link), row("/r/site/cfg", link), row("/r/site/gone", link), row("/r/site/pipe", 0o010644), row("/r/site/sub", DIR)],
    "/r/site/sub": [row("/r/site/sub/b", FILE, 4)],
    "/r/current": [row("/r/current/c", FILE, 5)],
  };
  const batch = await readTree([row("/r/site", DIR), row("/r/top", FILE, 1), row("/r/current", link)], {
    list: async (path) => lists[path] ?? Promise.reject(new Error(`no ${path}`)),
    stat: async (path) => {
      if (path.endsWith("gone")) throw new Error("dangling");
      return { is_dir: !path.endsWith("cfg"), size: 9 };
    },
    special: new Error("special"),
  }, new AbortController().signal);
  assert.deepEqual(batch.dirs, ["site", "current", "site/sub"]);
  assert.deepEqual(batch.files.map((f) => `${f.dir}|${f.name}|${f.size}|${f.source}`).sort(), [
    "current|c|5|/r/current/c", "site/sub|b|4|/r/site/sub/b", "site|a|3|/r/site/a", "site|cfg|9|/r/site/cfg", "|top|1|/r/top",
  ].sort());
  assert.equal(batch.links, 1);
  assert.deepEqual(batch.unreadable.map((f) => f.path), ["site/gone", "site/pipe"]);
});

test("single files are compared with the target folder, without case where it has none", async () => {
  const batch: Batch<unknown> = { dirs: [], files: ["README", "new"].map((name) => ({ dir: "", name, size: 1, source: name })), unreadable: [], links: 0 };
  const { asked, items, target } = server({ "/srv/readme": 7 });
  assert.equal((await go(batch, { ...target, ignoresCase: true })).skipped, 1);
  assert.deepEqual(asked, [1]);
  assert.equal(items.get("/srv/new"), 1);
  assert.equal((await go(batch, target)).skipped, 1);
  assert.equal(items.get("/srv/README"), 1);
});

test("one of several folders cannot be made: the others are sent", async () => {
  const batch: Batch<unknown> = { dirs: ["no", "yes"], files: ["no", "yes"].map((dir) => ({ dir, name: "f", size: 1, source: null })), unreadable: [], links: 0 };
  const { target } = server({}, ["/srv/no"]);
  const result = await go(batch, target);
  assert.deepEqual({ sent: result.sent, failed: result.failed, first: result.first?.path }, { sent: 1, failed: 2, first: "no" });
});

test("after a lost connection only what is missing is sent, without a second question", async () => {
  const names = Array.from({ length: 12 }, (_, i) => `f${i}`);
  const batch: Batch<string> = { dirs: ["d"], files: names.map((name) => ({ dir: "d", name, size: 1, source: name })), unreadable: [], links: 0 };
  const memory = newMemory<string>();
  const { target } = server({ "/srv/d": "dir", "/srv/d/f3": 1 });
  const log: string[] = [];
  let questions = 0;
  let lineUp = false;
  const line: Target<string> = {
    ...(target as Target<string>),
    mayOverwrite: async () => (questions++, true),
    lost: (reason) => reason === "gone",
    async send(item) {
      await new Promise((r) => setTimeout(r, 1));
      if (!lineUp && log.length >= 5) throw "gone";
      log.push(item.name);
    },
  };
  const { signal } = new AbortController();
  await assert.rejects(sendBatch(batch, line, () => undefined, signal, memory), (reason) => reason === "gone");
  const before = log.length;
  assert.ok(before < names.length);
  lineUp = true;
  const seen: number[] = [];
  const result = await sendBatch(batch, line, (p) => seen.push(p.files.done), signal, memory);
  assert.equal(seen[0], before);
  assert.deepEqual([...log].sort(), [...names].sort());
  assert.deepEqual([result.sent, result.failed, result.bytes, questions], [12, 0, 12, 1]);
});

test("another try after a failure sends the failed file only and does not ask about it", async () => {
  const { target, asked } = server({}, ["/srv/bad"]);
  const batch: Batch<unknown> = { dirs: [], files: ["good", "bad"].map((name) => ({ dir: "", name, size: 1, source: null })), unreadable: [], links: 0 };
  const memory = newMemory<unknown>();
  const { signal } = new AbortController();
  assert.equal((await sendBatch(batch, target, () => undefined, signal, memory)).failed, 1);
  const again = server({ "/srv/good": 1, "/srv/bad": 1 });
  const sent: string[] = [];
  memory.plan = null;
  const result = await sendBatch(batch, { ...again.target, send: async (item) => void sent.push(item.name) }, () => undefined, signal, memory);
  assert.deepEqual([sent, result.sent, result.failed], [["bad"], 2, 0]);
  assert.deepEqual([asked, again.asked], [[], []]);
});
