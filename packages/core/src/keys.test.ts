import { describe, expect, it } from "vitest";
import { singleKeyApplies } from "./keys";

const plain = { altKey: false, ctrlKey: false, metaKey: false };

describe("singleKeyApplies", () => {
  it("applies while on with no modifier but Shift, never with Ctrl, Alt or ⌘", () => {
    expect(singleKeyApplies(true, plain)).toBe(true);
    expect(singleKeyApplies(false, plain)).toBe(false);
    expect(singleKeyApplies(true, { ...plain, ctrlKey: true })).toBe(false);
    expect(singleKeyApplies(true, { ...plain, altKey: true })).toBe(false);
    expect(singleKeyApplies(true, { ...plain, metaKey: true })).toBe(false);
  });
});
