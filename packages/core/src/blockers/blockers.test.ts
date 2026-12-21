import type { BlockerJson } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { byHandLabel, clearsLabel, kindLabel, sortBlockers, toneOf, worstTone } from "./blockers";

const card = (id: string, raised: string, tone = "info"): BlockerJson => ({
  detail: null,
  done_button: false,
  id,
  kind: "wait",
  name: "wait-pr-checks-done",
  owner: null,
  probe: null,
  prose: "p",
  raised,
  raised_by: "Ann",
  clears: { kind: "checks", ref: null },
  rung: 0,
  session: "Ann",
  slug: "t",
  target: null,
  tone,
});

describe("worstTone", () => {
  it("is danger over warn over info, and null for none", () => {
    expect(worstTone([])).toBeNull();
    expect(worstTone([card("B1", "2027-01-01T00:00:00Z")])).toBe("info");
    expect(
      worstTone([card("B1", "x", "info"), card("B2", "x", "warn"), card("B3", "x", "danger")]),
    ).toBe("danger");
    expect(worstTone([card("B1", "x", "info"), card("B2", "x", "warn")])).toBe("warn");
  });

  it("reads an unknown tone as info", () => {
    expect(toneOf({ tone: "mauve" })).toBe("info");
  });
});

describe("sortBlockers", () => {
  it("mixes cards and links, oldest first, an undated one last", () => {
    const sorted = sortBlockers([
      card("B2", "2027-01-03T00:00:00Z"),
      card("B4", "2027-01-01T00:00:00Z"),
      card("B3", "not a date"),
      card("B1", "2027-01-02T00:00:00Z"),
    ]);
    expect(sorted.map((b) => b.id)).toEqual(["B4", "B1", "B2", "B3"]);
  });
});

describe("clearsLabel", () => {
  const VOCAB = { ticket: { many: "jobs", one: "job" } };
  const label = (kind: string, ref: string | null) => clearsLabel({ kind, ref }, VOCAB);

  it("names the pull request, run or moment a wait card ends on", () => {
    expect(label("checks", "acme/app#304")).toBe("checks on #304 finish");
    expect(label("checks", null)).toBe("the PR's checks finish");
    expect(label("trunk-checks", "acme/app#304")).toBe("checks on #304's merge commit finish");
    expect(label("run", "https://github.com/acme/app/actions/runs/991")).toBe("run 991 finishes");
    expect(label("merged", "acme/app#795")).toBe("#795 merges");
    expect(label("merged", null)).toBe("the PRs merge");
    expect(label("outside-pr", "other/lib#12")).toBe("other/lib#12 merges or closes");
    expect(label("node", "mini")).toBe("node mini is online");
    expect(label("live", "abcdef0123456")).toBe("abcdef0 is live");
    expect(label("time", "2026-12-22T09:00+01:00")).toBe("2026-12-22T09:00+01:00 passes");
    expect(label("window", "Mon-Thu 09:00-17:00 Europe/Paris")).toBe(
      "the window Mon-Thu 09:00-17:00 Europe/Paris opens",
    );
    expect(label("probe", "staging-green")).toBe("probe staging-green passes");
    expect(label("local-jobs", "Ann")).toBe("Ann's sub-agents and background jobs settle");
  });

  it("names the task a link waits on in the workspace's word for a ticket", () => {
    expect(label("task", "db-migration")).toBe("job db-migration closes");
  });

  it("names the session a rule or broken card waits on", () => {
    expect(label("moved-on", "Cy")).toBe("Cy's next call passes or its turn ends");
    expect(label("declared", "Ann")).toBe("Ann records what it waits on");
    expect(label("declared", null)).toBe("the session records what it waits on");
    expect(label("declared-or-works", "Ann")).toBe("Ann records what it waits on or works again");
    expect(label("wait-checked", null)).toBe("the wait card's condition runs");
    expect(label("moves", "Ann")).toBe("Ann takes a turn again");
    expect(label("recovers", "Ann")).toBe("Ann's agent runs again");
    expect(label("provider", "Ann")).toBe("the model provider recovers");
  });

  it("is null for a card only a hand ends, and a kind the server newly invents reads as one", () => {
    expect(label("hand", "user")).toBeNull();
    expect(label("teleport", null)).toBeNull();
    expect(byHandLabel({ kind: "hand", ref: "user" })).toBe("clears only by hand (your call)");
    expect(byHandLabel({ kind: "hand", ref: "Dee" })).toBe("clears only by hand (Dee's call)");
    expect(byHandLabel({ kind: "hand", ref: null })).toBe("clears only by hand");
  });
});

describe("kindLabel", () => {
  it("names the case of a wait", () => {
    expect(kindLabel({ kind: "wait", name: "wait-pr-checks-done" })).toBe("waits: pr-checks-done");
    expect(kindLabel({ kind: "wait", name: "probe:staging-green" })).toBe("waits: probe");
    expect(kindLabel({ kind: "broken-agent", name: "undeclared-stop" })).toBe("broken: agent");
  });
});
