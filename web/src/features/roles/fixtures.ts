import type { SlotRow } from "@overlord/api/client/types.gen";

const TARGET = {
  base: "main",
  default_base: "main",
  off_default: false,
  repo: "acme/overlord",
};

/** The self-review a slot's holder recorded on its head. */
export const SELF_REVIEW = {
  findings: 0,
  session: "Ann",
  sha: "6df827ff3a1c9d0b2e4f5a6b7c8d9e0f1a2b3c4d",
  summary: "Nothing found.",
  tool: "omp-review",
  ts: 1_768_464_000,
} as const;

/** A merge slot of acme/overlord's main, ready, `over` its differences. */
export function slot(n: number, over: Partial<SlotRow>): SlotRow {
  return {
    ...TARGET,
    age_seconds: 0,
    areas: ["crates/overlord/src/merge"],
    carried_by: null,
    carries: [],
    checks: { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] },
    depends: [],
    eta_minutes: null,
    after: null,
    expires: null,
    head: "6df827ff",
    hold: null,
    landed: null,
    migrations: null,
    position: null,
    pr: null,
    self_review: null,
    session: "Ann",
    size: "small",
    slot: n,
    slug: `item-${n}`,
    state: "ready",
    train: null,
    train_state: null,
    waiting: "",
    ...over,
  };
}

/** A slot riding acme/acme-flock's train 3, by its pull request. */
export function carriage(pr: number, over: Partial<SlotRow>): SlotRow {
  return slot(pr - 300, {
    base: "main",
    pr,
    repo: "acme/acme-flock",
    self_review: SELF_REVIEW,
    train: 3,
    train_state: "assembling",
    ...over,
  });
}
