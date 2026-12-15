import { describe, expect, it } from "vitest";

/** Every module of the component catalogue: the files beside this test that are neither stories nor tests. */
const COMPONENTS: Record<string, unknown> = import.meta.glob([
  "./*.tsx",
  "!./*.stories.tsx",
  "!./*.test.tsx",
]);
const STORIES: Record<string, unknown> = import.meta.glob("./*.stories.tsx");

describe("the component catalogue", () => {
  it("reads every component and story file", () => {
    expect(Object.keys(COMPONENTS).length).toBeGreaterThanOrEqual(32);
    expect(Object.keys(STORIES).length).toBeGreaterThanOrEqual(32);
  });

  it("has a story file for every component", () => {
    const catalogued = new Set(
      Object.keys(STORIES).map((path) =>
        path.replace(/^\.\//u, "").replace(/\.stories\.tsx$/u, ""),
      ),
    );
    const missing = Object.keys(COMPONENTS)
      .map((path) => path.replace(/^\.\//u, "").replace(/\.tsx$/u, ""))
      .filter((name) => !catalogued.has(name));
    expect(missing).toEqual([]);
  });
});
