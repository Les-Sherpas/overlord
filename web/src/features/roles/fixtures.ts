import type { SlotRow } from "@overlord/api/client/types.gen";

const TARGET = {
  base: "main",
  default_base: "main",
  off_default: false,
  repo: "acme/overlord",
};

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
    expires: null,
    head: "6df827ff",
    hold: null,
    landed: null,
    position: null,
    pr: null,
    review: "",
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
    review: "approved (6df827f)",
    train: 3,
    train_state: "assembling",
    ...over,
  });
}
