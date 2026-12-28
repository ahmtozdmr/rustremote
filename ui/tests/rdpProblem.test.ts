import assert from "node:assert/strict";
import { test } from "node:test";
import { withoutNlaHelps } from "../src/rdpProblem.ts";

test("going on without NLA is offered only where it can help", () => {
  for (const kind of ["login_unclear", "password_expired", "no_domain_controller"] as const) assert.ok(withoutNlaHelps(kind), kind);
  for (const kind of ["account_locked", "account_disabled", "not_allowed", "nla_required", "security", "timeout"] as const) assert.ok(!withoutNlaHelps(kind), kind);
});
