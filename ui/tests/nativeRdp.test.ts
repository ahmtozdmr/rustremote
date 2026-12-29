import assert from "node:assert/strict";
import { test } from "node:test";
import en from "../src/i18n/en.ts";
import tr from "../src/i18n/tr.ts";
import { endCode, endTextKey, isFailure, menuAreas, placementOf } from "../src/nativeRdp.ts";
import { asText, explain, mayRetry } from "../src/rdpProblem.ts";

const KINDS = ["closed", "signed_out", "by_server", "host_not_found", "timeout", "connect_failed", "closed_early", "not_ready", "redirected", "connection_lost", "login_failed", "login_unclear", "no_domain_controller", "account_locked", "account_disabled", "account_expired", "account_restricted", "password_expired", "not_allowed", "clock_skew", "nla_required", "credentials_refused", "security", "licensing", "out_of_memory", "other"] as const;

test("every way an RDP session ends has a text in both languages", () => {
  for (const [lang, dict] of [["en", en], ["tr", tr]] as const) {
    const t = (key: string) => (dict as Record<string, string>)[key] ?? assert.fail(`${lang}: ${key}`);
    for (const kind of KINDS) {
      const end = { type: "disconnected", reason: 1, kind, text: null } as const;
      if (!isFailure(end)) {
        t(endTextKey(end));
        continue;
      }
      const { title, text, steps } = explain(kind, t);
      assert.ok(title && text && steps.length <= 2 && steps.every((step) => step.trim() === step && step.length > 0), `${lang}: ${kind}`);
    }
  }
  assert.equal(endTextKey({ type: "fatal", code: 3 }), "mstsc.fatal");
});

test("the copied text holds the explanation and the code", () => {
  assert.equal(asText({ title: "T", text: "why", steps: ["a", "b"] }, "code 5"), "T\nwhy\n\n- a\n- b\n\ncode 5");
});

test("a refused account is not tried again by itself", () => {
  for (const kind of ["login_failed", "account_locked", "password_expired", "not_allowed"] as const) assert.equal(mayRetry(kind), false, kind);
  for (const kind of ["timeout", "connect_failed", "no_domain_controller", null, undefined] as const) assert.equal(mayRetry(kind), true, String(kind));
});

test("only a close by the user or the server is not a failure", () => {
  for (const kind of KINDS) {
    assert.equal(isFailure({ type: "disconnected", reason: 1, kind, text: null }), !["closed", "signed_out", "by_server"].includes(kind), kind);
  }
  assert.equal(isFailure({ type: "fatal", code: 0 }), true);
});

test("the code shown is the control's own number", () => {
  assert.equal(endCode({ type: "disconnected", reason: 2308, kind: "connection_lost", text: null }), 2308);
  assert.equal(endCode({ type: "fatal", code: 7 }), 7);
});

test("a tab's place is sent in CSS pixels with the pixel ratio", () => {
  assert.deepEqual(placementOf({ left: 288.8, top: 40, width: 1000.4, height: 600 }, 1.5, true), {
    bounds: { x: 288.8, y: 40, width: 1000.4, height: 600 },
    scale: 1.5,
    visible: true,
  });
  assert.deepEqual(placementOf(undefined, 0, false), { bounds: { x: 0, y: 0, width: 1, height: 1 }, scale: 1, visible: false });
});

test("the areas of open menus leave out one that is not laid out yet", () => {
  const menu = (left: number, top: number, width: number, height: number) => ({ getBoundingClientRect: () => ({ left, top, width, height }) });
  assert.deepEqual(menuAreas([menu(208, 32, 282, 382), menu(0, 0, 0, 0), menu(490, 160, 192, 90)]), [
    { x: 208, y: 32, width: 282, height: 382 },
    { x: 490, y: 160, width: 192, height: 90 },
  ]);
});
