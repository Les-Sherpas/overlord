import { describe, expect, it } from "vitest";
import {
  clampRailWidth,
  RAIL_WIDTH_DEFAULT_PX,
  RAIL_WIDTH_MAX_PX,
  RAIL_WIDTH_MIN_PX,
} from "./railWidth";

describe("clampRailWidth", () => {
  it("keeps a width inside the bounds, rounded to a pixel", () => {
    expect(clampRailWidth(300.4)).toBe(300);
  });

  it("holds a drag past either bound at that bound", () => {
    expect(clampRailWidth(10)).toBe(RAIL_WIDTH_MIN_PX);
    expect(clampRailWidth(5000)).toBe(RAIL_WIDTH_MAX_PX);
  });

  it("falls back to the default when nothing usable is stored", () => {
    expect(clampRailWidth(undefined)).toBe(RAIL_WIDTH_DEFAULT_PX);
    expect(clampRailWidth(Number.NaN)).toBe(RAIL_WIDTH_DEFAULT_PX);
  });
});
