import type { DisconnectKind } from "./api";

/** Ends that need no explanation: the user or the server chose them. */
export const EXPECTED: readonly DisconnectKind[] = ["closed", "signed_out", "by_server"];

/** The account was refused. Trying again by itself could lock it. */
const REFUSED: readonly DisconnectKind[] = ["login_failed", "login_unclear", "account_locked", "account_disabled", "account_expired", "account_restricted", "password_expired", "not_allowed"];

export function mayRetry(problem: DisconnectKind | null | undefined): boolean {
  return !problem || !REFUSED.includes(problem);
}

/** Another RDP mode may get through where the built-in client did not. */
export function otherModeHelps(problem: DisconnectKind): boolean {
  return ["login_unclear", "security", "closed_early", "not_ready", "redirected", "other"].includes(problem);
}

/** NLA did not get through; without it the server may show its own sign-in screen. Not for a closed account. */
export function withoutNlaHelps(problem: DisconnectKind): boolean {
  return ["login_failed", "login_unclear", "no_domain_controller", "account_restricted", "password_expired", "clock_skew"].includes(problem);
}

export interface Explanation {
  /** What happened. */
  title: string;
  /** Why that can be. */
  text: string;
  /** What to try, the likeliest first. */
  steps: string[];
}

export function explain(kind: DisconnectKind, t: (key: string) => string): Explanation {
  return { title: t(`rdperr.${kind}.title`), text: t(`rdperr.${kind}.text`), steps: t(`rdperr.${kind}.try`).split("\n") };
}

/** All of it as plain text, to send to somebody. */
export function asText({ title, text, steps }: Explanation, detail: string): string {
  return [title, text, "", ...steps.map((step) => `- ${step}`), "", detail].join("\n");
}
