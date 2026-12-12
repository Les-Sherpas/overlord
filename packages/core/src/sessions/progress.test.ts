import { describe, expect, it } from "vitest";
import { marginOf, progressText, remainderText } from "./progress";

describe("the watcher's progress in words", () => {
  it("widens the margin as the confidence falls", () => {
    expect(marginOf(1)).toBe(0);
    expect(marginOf(0.8)).toBe(10);
    expect(marginOf(0)).toBe(50);
    expect(marginOf(1.4)).toBe(0);
  });

  it("says the percent, the margin and the confidence together", () => {
    expect(progressText(0.8, 0.83)).toBe("80%, ±9 points, confidence 83%");
  });
});

describe("the remainder", () => {
  it("joins the minutes and what is left into one line", () => {
    expect(remainderText("review, rebase and merge", 20)).toBe(
      "about 20 min left: review, rebase and merge",
    );
  });

  it("says only what the state holds, and nothing when it holds neither", () => {
    expect(remainderText("review, rebase and merge", undefined)).toBe("review, rebase and merge");
    expect(remainderText(undefined, 20)).toBe("about 20 min left");
    expect(remainderText(undefined, undefined)).toBe("");
    expect(remainderText("   ", undefined)).toBe("");
  });
});
