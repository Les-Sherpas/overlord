import { describe, expect, it } from "vitest";
import { DEFAULT_SORT, sortChoice, sortOfChoice } from "./sortChoice";

const ORDER = [{ desc: false, id: "order" }];

describe("the View menu's Sort", () => {
  it("reads the page's own order, and a sort on a column it does not offer, as Default", () => {
    expect(sortChoice(ORDER, ["name", "for"], ORDER)).toBe(DEFAULT_SORT);
    expect(sortChoice([], ["name"], ORDER)).toBe(DEFAULT_SORT);
    // A page whose default sorts on an offered column still reads Default there.
    expect(sortChoice([{ desc: false, id: "name" }], ["name"], [{ desc: false, id: "name" }])).toBe(
      DEFAULT_SORT,
    );
  });

  it("reads a sort on an offered column as that column and direction, its first key only", () => {
    expect(
      sortChoice(
        [
          { desc: true, id: "for" },
          { desc: false, id: "name" },
        ],
        ["name", "for"],
        ORDER,
      ),
    ).toBe("for:desc");
  });

  it("sets the page's default for Default, else one key, a column id with a colon kept whole", () => {
    expect(sortOfChoice(DEFAULT_SORT, ORDER)).toEqual(ORDER);
    expect(sortOfChoice("name:asc", ORDER)).toEqual([{ desc: false, id: "name" }]);
    expect(sortOfChoice("a:b:desc", ORDER)).toEqual([{ desc: true, id: "a:b" }]);
  });
});
