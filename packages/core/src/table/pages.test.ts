import { describe, expect, it } from "vitest";
import { pageCount, pageList } from "./pages";

describe("the pager's pages", () => {
  it("counts one page for an empty list, and a partial last page", () => {
    expect(pageCount(0, 50)).toBe(1);
    expect(pageCount(383, 50)).toBe(8);
    expect(pageCount(400, 50)).toBe(8);
  });

  it("offers the first, the last and the current page's neighbours, a gap where it skips", () => {
    expect(pageList(5, 9)).toEqual([1, { after: 1 }, 4, 5, 6, { after: 6 }, 9]);
    expect(pageList(1, 8)).toEqual([1, 2, { after: 2 }, 8]);
    expect(pageList(8, 8)).toEqual([1, { after: 1 }, 7, 8]);
  });

  it("shows a lone skipped page rather than a gap hiding it", () => {
    expect(pageList(4, 8)).toEqual([1, 2, 3, 4, 5, { after: 5 }, 8]);
    expect(pageList(1, 3)).toEqual([1, 2, 3]);
    expect(pageList(1, 1)).toEqual([1]);
  });
});
