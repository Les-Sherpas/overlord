import { describe, expect, it } from "vitest";
import { clampRailWidth } from "./railWidth";

describe("clampRailWidth", () => {
  it("keeps a width inside the bounds, rounded to a pixel", () => {
    expect(clampRailWidth(300.4)).toBe(300);
  });
});
