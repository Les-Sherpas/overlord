import { describe, expect, it } from "vitest";
import { nextHighlight } from "./highlight";

describe("nextHighlight", () => {
  it("steps down and up", () => {
    expect(nextHighlight(1, 1, 4)).toBe(2);
    expect(nextHighlight(2, -1, 4)).toBe(1);
  });

  it("wraps round the ends", () => {
    expect(nextHighlight(3, 1, 4)).toBe(0);
    expect(nextHighlight(0, -1, 4)).toBe(3);
  });

  it("stays on the one row of a list of one", () => {
    expect(nextHighlight(0, 1, 1)).toBe(0);
    expect(nextHighlight(0, -1, 1)).toBe(0);
  });

  it("stays at the top of an empty list", () => {
    expect(nextHighlight(0, 1, 0)).toBe(0);
    expect(nextHighlight(0, -1, 0)).toBe(0);
  });
});
