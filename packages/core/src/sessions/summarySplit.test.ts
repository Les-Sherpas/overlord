import { describe, expect, it } from "vitest";
import {
  clampSummary,
  HISTORY_MIN_PX,
  percentOfPanel,
  SPLIT_STEP_PX,
  SUMMARY_MIN_PX,
  summaryKeyTarget,
  summaryMaxPx,
} from "./summarySplit";

const PANEL = 800;

describe("the summary's height in a ticket panel", () => {
  it("leaves the history its floor, and never takes the summary under its own", () => {
    expect(summaryMaxPx(PANEL)).toBe(PANEL - HISTORY_MIN_PX);
    expect(clampSummary(5000, PANEL)).toBe(PANEL - HISTORY_MIN_PX);
    expect(clampSummary(10, PANEL)).toBe(SUMMARY_MIN_PX);
    expect(clampSummary(300.6, PANEL)).toBe(301);
  });

  it("keeps the summary's floor in a panel too short to hold both", () => {
    expect(summaryMaxPx(150)).toBe(SUMMARY_MIN_PX);
    expect(clampSummary(400, 150)).toBe(SUMMARY_MIN_PX);
  });
});

describe("the handle's keys", () => {
  it("moves the split a step up with ↑ and down with ↓", () => {
    expect(summaryKeyTarget("ArrowUp", 300, PANEL)).toBe(300 - SPLIT_STEP_PX);
    expect(summaryKeyTarget("ArrowDown", 300, PANEL)).toBe(300 + SPLIT_STEP_PX);
  });

  it("goes to the summary's least with Home and its most with End", () => {
    expect(summaryKeyTarget("Home", 300, PANEL)).toBe(SUMMARY_MIN_PX);
    expect(summaryKeyTarget("End", 300, PANEL)).toBe(PANEL - HISTORY_MIN_PX);
  });

  it("stops at either end instead of passing it", () => {
    expect(summaryKeyTarget("ArrowUp", SUMMARY_MIN_PX, PANEL)).toBe(SUMMARY_MIN_PX);
    expect(summaryKeyTarget("ArrowDown", PANEL - HISTORY_MIN_PX, PANEL)).toBe(
      PANEL - HISTORY_MIN_PX,
    );
  });

  it("leaves every other key to the browser", () => {
    expect(summaryKeyTarget("Enter", 300, PANEL)).toBeNull();
    expect(summaryKeyTarget("ArrowLeft", 300, PANEL)).toBeNull();
  });
});

describe("the handle's value", () => {
  it("says the summary's share of the panel, nothing while the panel is unmeasured", () => {
    expect(percentOfPanel(200, PANEL)).toBe(25);
    expect(percentOfPanel(200, 0)).toBe(0);
  });
});
