import { describe, expect, it } from "vitest";
import { nextHighlight } from "./highlight";

describe("nextHighlight", () => {
  it("wraps round the ends", () => {
    expect(nextHighlight(3, 1, 4)).toBe(0);
    expect(nextHighlight(0, -1, 4)).toBe(3);
  });

  it("stays at the top of an empty list", () => {
    expect(nextHighlight(0, 1, 0)).toBe(0);
    expect(nextHighlight(0, -1, 0)).toBe(0);
  });
});
