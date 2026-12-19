import { describe, expect, it } from "vitest";
import { autoMergeLine, slotEntry, slotQueues } from "./board";

const NOW = 1_800_000_030_000;

function slot(slot: number, over: object = {}) {
  return {
    areas: [],
    base: "main",
    carried_by: null,
    carries: [],
    default_base: "main",
    depends: [],
    eta_minutes: null,
    expires: null,
    head: "",
    hold: null,
    landed: null,
    off_default: false,
    pr: slot + 100,
    position: null,
    repo: "o/r",
    self_review: null,
    session: "Ann",
    size: "small" as const,
    slot,
    slug: `t${slot}`,
    state: "ready" as const,
    train: null,
    train_state: null,
    waiting: "",
    ...over,
  };
}

describe("slotQueues", () => {
  it("groups slots by repository and base and lists each in calling order, slots out of the order last by number", () => {
    const queues = slotQueues([
      slot(5, { position: null }),
      slot(9, { base: "dev" }),
      slot(4, { position: 2 }),
      slot(3, { position: 1 }),
      slot(2, { position: null }),
    ]);
    expect(queues.map((q) => [q.target, q.slots.map((s) => s.slot)])).toEqual([
      ["o/r#dev", [9]],
      ["o/r#main", [3, 4, 2, 5]],
    ]);
  });
});

describe("autoMergeLine", () => {
  it("says who decides that a ready slot is called, for each option", () => {
    expect(autoMergeLine("yes")).toBe("Auto-merge is yes: the orchestrator calls a ready slot.");
    expect(autoMergeLine("no")).toBe("Auto-merge is no: every ready slot waits for you.");
    expect(autoMergeLine("ask")).toBe(
      "Auto-merge is ask: the orchestrator asks you before it calls each slot.",
    );
    expect(autoMergeLine("deploys-ask")).toBe(
      "Auto-merge is deploys-ask: the orchestrator calls a ready slot, but asks you first on a repository whose merge deploys.",
    );
  });
});

describe("slotEntry", () => {
  it("reads held for a slot its session holds back, and only then", () => {
    expect(slotEntry(slot(1), NOW).held).toBe(false);
    expect(slotEntry(slot(2, { hold: "the release waits", state: "preparing" }), NOW).held).toBe(
      true,
    );
  });
  it("names the base of a pull request that is not on the default branch and says nothing otherwise", () => {
    expect(slotEntry(slot(1), NOW).offDefault).toBe("");
    expect(slotEntry(slot(2, { base: "release", off_default: true }), NOW).offDefault).toBe(
      "release, not main",
    );
  });

  it("reads a called slot as up now with its deadline", () => {
    const entry = slotEntry(
      slot(452, { expires: "2027-01-15T08:45:30Z", position: 1, state: "called" }),
      NOW,
    );
    expect(entry).toMatchObject({ clock: "due in 45m", number: "#452", place: "now" });
  });

  it("reads a slot with no pull request as waiting on one, with its estimate and no turn", () => {
    const entry = slotEntry(slot(455, { eta_minutes: 20, pr: null, state: "ordered" }), NOW);
    expect(entry).toMatchObject({ clock: "ETA 20m", place: "—", target: "no PR yet" });
  });

  it("reads an expired slot's lapse and a ready slot's turn as an ordinal", () => {
    expect(
      slotEntry(slot(1, { expires: "2027-01-15T07:50:30Z", state: "expired" }), NOW).clock,
    ).toBe("expired 10m ago");
    expect(
      [1, 2, 3, 4, 11, 12, 21, 22].map((n) => slotEntry(slot(1, { position: n }), NOW).place),
    ).toEqual(["1st", "2nd", "3rd", "4th", "11th", "12th", "21st", "22nd"]);
  });
});
