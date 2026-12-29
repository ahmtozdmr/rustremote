import assert from "node:assert/strict";
import { test } from "node:test";
import { otherModeHelps, withoutNlaHelps } from "../src/rdpProblem.ts";

test("going on without NLA is offered only where it can help", () => {
  for (const kind of ["login_unclear", "password_expired", "no_domain_controller"] as const) assert.ok(withoutNlaHelps(kind), kind);
  for (const kind of ["account_locked", "account_disabled", "not_allowed", "nla_required", "security", "timeout"] as const) assert.ok(!withoutNlaHelps(kind), kind);
});

test("another RDP mode is offered where the built-in client is the limit", () => {
  for (const kind of ["redirected", "not_ready", "security", "other"] as const) assert.ok(otherModeHelps(kind), kind);
  for (const kind of ["login_failed", "account_locked", "timeout", "connection_lost"] as const) assert.ok(!otherModeHelps(kind), kind);
});
