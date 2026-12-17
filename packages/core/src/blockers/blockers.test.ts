import type { BlockerJson } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { kindLabel, sortBlockers, toneOf, worstTone } from "./blockers";

const card = (id: string, raised: string, tone = "info"): BlockerJson => ({
  detail: null,
  id,
  kind: "wait",
  name: "wait-pr-checks-done",
  owner: null,
  probe: null,
  prose: "p",
  raised,
  raised_by: "Ann",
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
      card("D:a:b", "2027-01-01T00:00:00Z"),
      card("B3", "not a date"),
      card("B1", "2027-01-02T00:00:00Z"),
    ]);
    expect(sorted.map((b) => b.id)).toEqual(["D:a:b", "B1", "B2", "B3"]);
  });
});

describe("kindLabel", () => {
  it("names the case of a wait", () => {
    expect(kindLabel({ kind: "wait", name: "wait-pr-checks-done" })).toBe("waits: pr-checks-done");
    expect(kindLabel({ kind: "wait", name: "probe:staging-green" })).toBe("waits: probe");
    expect(kindLabel({ kind: "broken-agent", name: "undeclared-stop" })).toBe("broken: agent");
  });
});
