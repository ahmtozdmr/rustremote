import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createCopies } from "../src/fileCopies.ts";
import { createQueue, type Attempt, type JobSpec, type Outcome } from "../src/sftpQueue.ts";
import { createTransfers } from "../src/transfers.ts";

const LOST = "lost";
const soon = () => new Promise((resolve) => setImmediate(resolve));

const open: (() => void)[] = [];
// Closes every tab, so nothing is left that keeps the test running.
after(() => open.forEach((close) => close()));

function setup() {
  const copies = createCopies();
  const transfers = createTransfers();
  const queue = createQueue(copies, transfers);
  const log: string[] = [];
  queue.use({
    pause: (_job, paused) => void log.push(paused ? "pause" : "go on"),
    end: async (_job, session) => void log.push(`end ${session}`),
    open: async (session) => void log.push(`open ${session}`),
    isLost: (reason) => reason === LOST,
    text: String,
  });
  open.push(() => queue.connected(new Map()));
  /** Attempts that run, by label. */
  const runs = new Map<string, { attempt: Attempt; ok: (outcome: Outcome) => void; fail: (reason: unknown) => void }>();
  const add = (label: string, tab = "a", more: Partial<JobSpec> = {}) =>
    queue.add({
      tab, label, writes: tab, dir: "/srv", ...more,
      run: (attempt) =>
        new Promise((ok, fail) => {
          runs.set(label, { attempt, ok, fail });
          attempt.signal.addEventListener("abort", () => fail("aborted"));
        }),
    });
  const phase = (id: number) => queue.list().find((job) => job.id === id)?.phase;
  const online = (sessions: Record<string, string | null>) => queue.connected(new Map(Object.entries(sessions)));
  return { queue, copies, transfers, log, runs, add, phase, online };
}

test("two transfers of a tab run at once, the next one waits for its turn", async () => {
  const { runs, add, phase, online } = setup();
  online({ a: "1", b: "2" });
  const ids = ["one", "two", "three"].map((label) => add(label));
  const other = add("other", "b");
  await soon();
  assert.deepEqual([...ids, other].map(phase), ["running", "running", "waiting", "running"]);
  runs.get("one")!.ok({ bytes: 3 });
  await soon();
  assert.deepEqual(ids.map(phase), ["done", "running", "running"]);
});

test("a lost transfer goes on with the new session of its tab", async () => {
  const { queue, copies, transfers, runs, add, phase, online } = setup();
  online({ a: "1", b: "9" });
  const id = add("copy", "a", { otherTab: "b", writes: "b" });
  await soon();
  runs.get("copy")!.attempt.report({ transferred: 5, total: 10 });
  online({ a: null, b: "9" });
  runs.get("copy")!.fail(LOST);
  await soon();
  assert.equal(phase(id), "lost");
  assert.equal(copies.list()[0]!.state, "lost");
  // It holds the tab, but does not keep the vault open.
  assert.deepEqual([transfers.kinds(["b"]), transfers.any()], [["sftp"], false]);
  online({ a: "2", b: "9" });
  await soon();
  assert.equal(phase(id), "running");
  assert.deepEqual([runs.get("copy")!.attempt.session("a"), runs.get("copy")!.attempt.session("b")], ["2", "9"]);
  assert.equal(queue.list()[0]!.progress.transferred, 5);
  runs.get("copy")!.ok({ bytes: 10 });
  await soon();
  assert.equal(phase(id), "done");
  assert.deepEqual(transfers.kinds(["a", "b"]), []);
});

test("the new session may be there before the old one has failed", async () => {
  const { runs, add, phase, online } = setup();
  online({ a: "1" });
  const id = add("up");
  await soon();
  online({ a: null });
  online({ a: "2" });
  runs.get("up")!.fail(LOST);
  await soon();
  assert.equal(phase(id), "running");
  assert.equal(runs.get("up")!.attempt.session("a"), "2");
});

test("without progress on a live connection it gives up after a few tries", async (context) => {
  const { queue, runs, add, phase, online } = setup();
  online({ a: "1" });
  const id = add("up");
  await soon();
  context.mock.timers.enable({ apis: ["setTimeout"] });
  let tries = 0;
  while (phase(id) !== "failed" && tries < 20) {
    tries++;
    runs.get("up")!.fail(LOST);
    await soon();
    context.mock.timers.tick(60_000);
    await soon();
  }
  assert.equal(tries, 6);
  queue.retry(id);
  await soon();
  assert.equal(phase(id), "running");
});

test("a pause gives its place to the next one and does not keep the vault open", async () => {
  const { queue, transfers, log, add, phase, online } = setup();
  online({ a: "1" });
  const ids = ["one", "two", "three"].map((label) => add(label));
  await soon();
  queue.hold(ids, true);
  await soon();
  assert.deepEqual([ids.map(phase), transfers.any()], [["running", "running", "waiting"], false]);
  queue.hold([ids[2]!], false);
  await soon();
  assert.equal(phase(ids[2]!), "running");
  queue.hold([ids[0]!], false);
  assert.equal(transfers.any(), true);
  assert.deepEqual(log.filter((line) => line === "pause").length, 3);
});

test("cancelling waits for the attempt; without one what is left is deleted", async () => {
  const { queue, transfers, copies, log, runs, add, phase, online } = setup();
  online({ a: "1" });
  const [one, two] = [add("one"), add("two")];
  await soon();
  runs.get("two")!.fail(LOST);
  await soon();
  assert.equal(phase(two!), "lost");
  await transfers.cancel(["a"], 1000);
  assert.deepEqual([phase(one!), phase(two!)], ["cancelled", "cancelled"]);
  assert.equal(log.filter((line) => line === "end 1").length, 2);
  assert.equal(copies.list().length, 0);
  assert.equal(queue.list().length, 2);
});

test("a failed transfer can be tried again or taken off the list", async () => {
  const { queue, transfers, log, runs, add, phase, online } = setup();
  let again = 0;
  online({ a: "1" });
  const id = add("up", "a", { again: () => void again++ });
  await soon();
  runs.get("up")!.fail("denied");
  await soon();
  assert.deepEqual([phase(id), queue.list()[0]!.error, transfers.kinds(["a"])], ["failed", "denied", []]);
  queue.retry(id);
  await soon();
  assert.deepEqual([phase(id), again, transfers.kinds(["a"])], ["running", 1, ["sftp"]]);
  runs.get("up")!.fail("denied");
  await soon();
  queue.dismiss(id);
  assert.deepEqual([queue.list().length, log.at(-1)], [0, "end 1"]);
});

test("the transfers of a closed tab end with it", async () => {
  const { queue, copies, runs, add, phase, online } = setup();
  online({ a: "1", b: "2" });
  const [failed, mine] = [add("failed"), add("mine")];
  const other = add("other", "b");
  await soon();
  runs.get("failed")!.fail("denied");
  await soon();
  online({ b: "2" });
  await soon();
  assert.deepEqual([phase(failed!), phase(mine!), phase(other)], [undefined, "cancelled", "running"]);
  assert.deepEqual(copies.list().map((copy) => copy.tab), ["b"]);
  assert.equal(queue.list().length, 2);
});
