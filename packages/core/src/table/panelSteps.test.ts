import { describe, expect, it } from "vitest";
import { stepTarget } from "./panelSteps";

const ORDER = ["a", "b", "c"];

describe("stepTarget", () => {
  it("steps to the next row on j and the one before on k, either case", () => {
    expect(stepTarget("b", ORDER, "j")).toBe("c");
    expect(stepTarget("b", ORDER, "k")).toBe("a");
    expect(stepTarget("b", ORDER, "J")).toBe("c");
  });

  it("goes nowhere past either end", () => {
    expect(stepTarget("c", ORDER, "j")).toBeUndefined();
    expect(stepTarget("a", ORDER, "k")).toBeUndefined();
  });

  it("from a row no longer drawn, opens the first on j and the last on k", () => {
    expect(stepTarget("gone", ORDER, "j")).toBe("a");
    expect(stepTarget("gone", ORDER, "k")).toBe("c");
  });

  it("opens nothing with no panel open or no row drawn", () => {
    expect(stepTarget(null, ORDER, "j")).toBeUndefined();
    expect(stepTarget("a", [], "j")).toBeUndefined();
    expect(stepTarget("a", [], "k")).toBeUndefined();
  });
});
