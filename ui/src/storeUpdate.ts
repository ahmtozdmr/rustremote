import type { SelfOutcome, StoreOutcome } from "./api";

type Outcome = StoreOutcome | SelfOutcome;

/** Why a step has to be repeated. */
export type StoreProblem = Exclude<Outcome, "done" | "cancelled">;

/** Where the update stands, from the Microsoft Store or from GitHub. Only the installation closes the app. */
export type StorePhase =
  | { step: "offered"; problem?: StoreProblem }
  | { step: "downloading"; share: number }
  | { step: "ready"; problem?: StoreProblem }
  | { step: "installing" }
  /** Reported as done although the app is still open. */
  | { step: "installed" };

/** The user pressed the button of the present step. */
export function begin(phase: StorePhase): StorePhase {
  if (phase.step === "offered") return { step: "downloading", share: 0 };
  if (phase.step === "ready") return { step: "installing" };
  return phase;
}

/** The running step ended. */
export function finish(phase: StorePhase, outcome: Outcome): StorePhase {
  const download = phase.step === "downloading";
  // What was downloaded is not usable any more: from the start.
  if (outcome === "damaged") return { step: "offered", problem: outcome };
  if (outcome === "done") return { step: download ? "ready" : "installed" };
  const step = download ? "offered" : "ready";
  return outcome === "cancelled" ? { step } : { step, problem: outcome };
}

export function working(phase: StorePhase): boolean {
  return phase.step === "downloading" || phase.step === "installing";
}
