import assert from "node:assert/strict";
import { test } from "node:test";
import { createTransfers } from "../src/transfers.ts";

/** Runs until it is aborted, then cleans up for `cleanupMs` and rejects like a cancelled command. */
const endless = (log: string[], cleanupMs = 5) => (signal: AbortSignal) =>
  new Promise<number>((_, reject) => {
    signal.addEventListener("abort", () => {
      setTimeout(() => {
        log.push("cleaned");
        reject({ code: "cancelled", message: "transfer cancelled" });
      }, cleanupMs);
    });
  });

test("cancel waits for the cleanup and only the transfer itself sees the error", async () => {
  const transfers = createTransfers();
  const log: string[] = [];
  const seen = transfers.run("tab1", "sftp", new AbortController(), endless(log)).catch((err) => err.code);
  assert.deepEqual(transfers.kinds(["tab1"]), ["sftp"]);
  await transfers.cancel(["tab1"], 1000);
  assert.deepEqual(log, ["cleaned"]);
  assert.equal(await seen, "cancelled");
  assert.deepEqual(transfers.kinds(["tab1"]), []);
});

test("other tabs and other kinds keep running", async () => {
  const transfers = createTransfers();
  const log: string[] = [];
  const controllers = [new AbortController(), new AbortController(), new AbortController()];
  const all = [
    transfers.run("tab1", "sftp", controllers[0]!, endless(log)),
    transfers.run("tab1", "rdp", controllers[1]!, endless(log)),
    transfers.run("tab2", "sftp", controllers[2]!, endless(log)),
  ].map((run) => run.catch(() => undefined));
  assert.deepEqual(transfers.kinds(["tab1", "tab2"]), ["sftp", "rdp"]);
  await transfers.cancel(["tab1"], 1000, "sftp");
  assert.deepEqual(controllers.map((c) => c.signal.aborted), [true, false, false]);
  await transfers.cancel(["tab1", "tab2"], 1000);
  await Promise.all(all);
  assert.deepEqual(transfers.kinds(["tab1", "tab2"]), []);
});

test("a cleanup that hangs does not block closing the tab", async () => {
  const transfers = createTransfers();
  void transfers.run("tab1", "sftp", new AbortController(), () => new Promise(() => undefined));
  const start = Date.now();
  await transfers.cancel(["tab1"], 30);
  assert.ok(Date.now() - start < 1000);
});

test("finished and failed transfers are forgotten", async () => {
  const transfers = createTransfers();
  assert.equal(await transfers.run("tab1", "sftp", new AbortController(), async () => 5), 5);
  await assert.rejects(transfers.run("tab1", "sftp", new AbortController(), () => Promise.reject(new Error("disk full"))));
  assert.deepEqual(transfers.kinds(["tab1"]), []);
  await transfers.cancel(["tab1"], 1000);
});

test("a copy between servers belongs to both tabs", async () => {
  const transfers = createTransfers();
  const stop = new AbortController();
  const run = transfers.run(["tab1", "tab2"], "sftp", stop, endless([])).catch(() => undefined);
  assert.deepEqual(transfers.kinds(["tab2"]), ["sftp"]);
  assert.deepEqual(transfers.kinds(["tab3"]), []);
  await transfers.cancel(["tab2"], 1000);
  await run;
  assert.ok(stop.signal.aborted);
  assert.deepEqual(transfers.kinds(["tab1"]), []);
});

test("any transfer counts until it has ended", async () => {
  const transfers = createTransfers();
  assert.equal(transfers.any(), false);
  const run = transfers.run("tab1", "sftp", new AbortController(), endless([])).catch(() => undefined);
  assert.equal(transfers.any(), true);
  await transfers.cancel(["tab1"], 1000);
  await run;
  assert.equal(transfers.any(), false);
});
