import { describe, expect, it } from "vitest";
import { lastProject, rememberProject } from "./lastProject";
import type { StringStore } from "./stringStore";

function memoryStore(): StringStore {
  const values = new Map<string, string>();
  return {
    read: (key) => values.get(key) ?? null,
    write: (key, value) => {
      if (value === null) {
        values.delete(key);
      } else {
        values.set(key, value);
      }
      return true;
    },
  };
}

describe("the last workspace opened", () => {
  it("opens the default until one is remembered, then the one remembered", () => {
    const store = memoryStore();
    expect(lastProject(store, "main")).toBe("main");
    rememberProject(store, "acme");
    expect(lastProject(store, "main")).toBe("acme");
  });

  it("opens the default when the store refuses", () => {
    const refusing: StringStore = { read: () => null, write: () => false };
    rememberProject(refusing, "acme");
    expect(lastProject(refusing, "main")).toBe("main");
  });
});
