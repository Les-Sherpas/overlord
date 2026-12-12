import { describe, expect, it } from "vitest";
import { valueCounts } from "./filters";

describe("valueCounts", () => {
  it("counts a list value once per item, merges values that read the same, most frequent first", () => {
    expect(
      valueCounts(
        new Map<unknown, number>([
          [["bug", "ui"], 2],
          ["ui", 1],
          [1, 1],
          ["1", 3],
          [undefined, 1],
          ["", 1],
        ]),
      ),
    ).toEqual([
      ["1", 4],
      ["ui", 3],
      ["bug", 2],
      ["", 2],
    ]);
  });
});
