import { describe, expect, it } from "vitest";
import { noReasonText, stateTone, waitReason } from "./tag";

describe("stateTone", () => {
  it.each([
    ["completed", "ok"],
    ["merged", "ok"],
    ["ci failed", "destructive"],
    ["blocked", "warn"],
    ["merge blocked", "warn"],
    ["waiting", "outline"],
    ["waiting review", "outline"],
    ["on hold", "warn"],
    ["testing", "outline"],
    ["not started", "outline"],
    ["Working on the redirect guard", "outline"],
  ])("reads %s as %s", (tag, tone) => {
    expect(stateTone(tag)).toBe(tone);
  });
});

describe("waitReason", () => {
  it("is what a waiting or blocked state waits on, trimmed", () => {
    expect(waitReason("waiting", " CI on vigie PRs ")).toBe("CI on vigie PRs");
    expect(waitReason("blocked", "the user's answer")).toBe("the user's answer");
  });

  it("never leaves a blocked state bare: one stored without a reason says so", () => {
    expect(waitReason("blocked", "  ")).toBe(noReasonText());
    expect(waitReason("blocked", undefined)).toBe(noReasonText());
  });

  it("is empty for a waiting state with no reason, and for any other tag", () => {
    expect(waitReason("waiting", undefined)).toBe("");
    expect(waitReason("implementing", "CI on #7")).toBe("");
  });
});
