import assert from "node:assert/strict";
import { test } from "node:test";
import { begin, finish, working, type StorePhase } from "../src/storeUpdate.ts";

const offered: StorePhase = { step: "offered" };

test("downloading leads to a separate installation", () => {
  const loading = begin(offered);
  assert.deepEqual(loading, { step: "downloading", share: 0 });
  const ready = finish(loading, "done");
  assert.deepEqual(ready, { step: "ready" });
  assert.deepEqual(begin(ready), { step: "installing" });
});

test("a no in the window of Windows leads back to the button", () => {
  assert.deepEqual(finish({ step: "downloading", share: 0.5 }, "cancelled"), offered);
  assert.deepEqual(finish({ step: "installing" }, "cancelled"), { step: "ready" });
});

test("a failed step can be repeated", () => {
  const download = finish({ step: "downloading", share: 0.5 }, "wifi_needed");
  assert.deepEqual(download, { step: "offered", problem: "wifi_needed" });
  assert.deepEqual(begin(download), { step: "downloading", share: 0 });
  const install = finish({ step: "installing" }, "failed");
  assert.deepEqual(install, { step: "ready", problem: "failed" });
  assert.deepEqual(begin(install), { step: "installing" });
});

test("a downloaded file that was changed is downloaded again", () => {
  assert.deepEqual(finish({ step: "installing" }, "damaged"), { step: "offered", problem: "damaged" });
});

test("nothing starts twice", () => {
  const loading: StorePhase = { step: "downloading", share: 0.5 };
  assert.equal(begin(loading), loading);
  assert.ok(working(loading) && working({ step: "installing" }));
  assert.ok(!working(offered) && !working({ step: "ready" }));
});

test("an app that is still open after the installation says so", () => {
  assert.deepEqual(finish({ step: "installing" }, "done"), { step: "installed" });
});
