import { describe, expect, it } from "vitest";
import { createSingleKeysSwitch, singleKeyApplies } from "./keys";
import type { StringStore } from "./stringStore";

function memoryStore(refuses = false): StringStore & { readonly values: Map<string, string> } {
  const values = new Map<string, string>();
  return {
    read: (key) => values.get(key) ?? null,
    values,
    write: (key, value) => {
      if (refuses) {
        return false;
      }
      if (value === null) {
        values.delete(key);
      } else {
        values.set(key, value);
      }
      return true;
    },
  };
}

const plain = { altKey: false, ctrlKey: false, metaKey: false };

describe("createSingleKeysSwitch", () => {
  it("is on until turned off, stored, and tells its readers of each flip", () => {
    const store = memoryStore();
    const keys = createSingleKeysSwitch(store);
    let flips = 0;
    const off = keys.subscribe(() => {
      flips += 1;
    });
    expect(keys.isOn()).toBe(true);
    keys.set(false);
    expect(keys.isOn()).toBe(false);
    expect(store.values.get("keys.single")).toBe("0");
    off();
    keys.set(true);
    expect(keys.isOn()).toBe(true);
    expect(flips).toBe(1);
  });

  it("keeps the choice for this visit when the store refuses", () => {
    const keys = createSingleKeysSwitch(memoryStore(true));
    keys.set(false);
    expect(keys.isOn()).toBe(false);
  });
});

describe("singleKeyApplies", () => {
  it("applies while on with no modifier but Shift, never with Ctrl, Alt or ⌘", () => {
    expect(singleKeyApplies(true, plain)).toBe(true);
    expect(singleKeyApplies(false, plain)).toBe(false);
    expect(singleKeyApplies(true, { ...plain, ctrlKey: true })).toBe(false);
    expect(singleKeyApplies(true, { ...plain, altKey: true })).toBe(false);
    expect(singleKeyApplies(true, { ...plain, metaKey: true })).toBe(false);
  });
});
