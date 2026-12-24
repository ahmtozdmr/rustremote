import type { StoreOutcome } from "./api";

/** Why a step has to be repeated. */
export type StoreProblem = Exclude<StoreOutcome, "done" | "cancelled">;

/** Where the update from the Microsoft Store stands. Only the installation closes the app. */
export type StorePhase =
  | { step: "offered"; problem?: StoreProblem }
  | { step: "downloading"; share: number }
  | { step: "ready"; problem?: StoreProblem }
  | { step: "installing" }
  /** Windows reports success although it did not close the app. */
  | { step: "installed" };

/** The user pressed the button of the present step. */
export function begin(phase: StorePhase): StorePhase {
  if (phase.step === "offered") return { step: "downloading", share: 0 };
  if (phase.step === "ready") return { step: "installing" };
  return phase;
}

/** The running step ended. */
export function finish(phase: StorePhase, outcome: StoreOutcome): StorePhase {
  const download = phase.step === "downloading";
  if (outcome === "done") return { step: download ? "ready" : "installed" };
  const step = download ? "offered" : "ready";
  return outcome === "cancelled" ? { step } : { step, problem: outcome };
}

export function working(phase: StorePhase): boolean {
  return phase.step === "downloading" || phase.step === "installing";
}
