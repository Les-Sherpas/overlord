import { describe, expect, it } from "vitest";
import {
  anchorAt,
  estimateOf,
  FIRST_ROW_PX,
  rangeOf,
  rowAt,
  rowTops,
  spansOf,
} from "./transcriptWindow";

const KEYS = ["a", "b", "c", "d", "e"];

describe("the window's row tops", () => {
  it("counts a measured row at its height and an unmeasured one at the measured rows' mean", () => {
    const heights = new Map([
      ["a", 100],
      ["c", 300],
    ]);
    const estimate = estimateOf(KEYS, heights);
    expect(estimate).toBe(200);
    expect([...rowTops(KEYS, heights, estimate)]).toEqual([0, 100, 300, 600, 800, 1000]);
  });

  it("counts every row at the first guess while none was measured", () => {
    expect(estimateOf(KEYS, new Map())).toBe(FIRST_ROW_PX);
  });
});

describe("the rows the window draws", () => {
  const tops = rowTops(KEYS, new Map(), 100);

  it("are the rows within the overscan of the view, clamped to the rows there are", () => {
    expect(rangeOf(tops, 150, 100, 0)).toEqual({ from: 1, to: 3 });
    expect(rangeOf(tops, 150, 100, 100)).toEqual({ from: 0, to: 4 });
    expect(rangeOf(tops, 0, 10_000, 0)).toEqual({ from: 0, to: 5 });
    expect(rangeOf(new Float64Array([0]), 0, 100, 100)).toEqual({ from: 0, to: 0 });
  });

  it("find the row holding a point, the first or last one past either end", () => {
    expect(rowAt(tops, -50)).toBe(0);
    expect(rowAt(tops, 250)).toBe(2);
    expect(rowAt(tops, 9_999)).toBe(4);
  });

  it("keep a focused row outside the window drawn, with spacers as tall as the rows left out", () => {
    const { spans, tail } = spansOf(tops, { from: 3, to: 5 }, [0]);
    expect(spans).toEqual([
      { from: 0, skip: 0, to: 1 },
      { from: 3, skip: 200, to: 5 },
    ]);
    expect(tail).toBe(0);
    expect(spansOf(tops, { from: 1, to: 2 }, []).tail).toBe(300);
  });
});

describe("the row the view reads", () => {
  it("is the row holding the view's top edge, and how far into it the edge is", () => {
    const tops = rowTops(KEYS, new Map(), 100);
    expect(anchorAt(KEYS, tops, 230)).toEqual({ key: "c", offset: 30 });
    expect(anchorAt([], new Float64Array([0]), 0)).toBeNull();
  });
});
