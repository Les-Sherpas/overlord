import { describe, expect, it } from "vitest";
import {
  CURSOR_MIN,
  MAP_SCALE,
  mapFillsColumn,
  mapView,
  scrollForCursor,
  scrollForPoint,
  sectionAt,
  sliderPercent,
  sliderStep,
  wheelPixels,
} from "./Minimap";

describe("sliderStep", () => {
  it("moves a tenth of the view on an arrow, a view on a page key", () => {
    expect(sliderStep("ArrowDown", 400, 1000)).toBe(40);
    expect(sliderStep("ArrowUp", 400, 1000)).toBe(-40);
    expect(sliderStep("PageDown", 400, 1000)).toBe(400);
    expect(sliderStep("PageUp", 400, 1000)).toBe(-400);
  });

  it("runs the whole way back or forward on Home and End", () => {
    expect(sliderStep("Home", 400, 1000)).toBe(-1000);
    expect(sliderStep("End", 400, 1000)).toBe(1000);
  });

  it("takes no other key", () => {
    expect(sliderStep("a", 400, 1000)).toBeUndefined();
    expect(sliderStep("Tab", 400, 1000)).toBeUndefined();
  });
});

describe("sectionAt", () => {
  const tops = [0, 100, 250];

  it("names the last section that starts at or above the map pixel, a map pixel being ten log pixels", () => {
    expect(sectionAt(tops, 0)).toBe(0);
    expect(sectionAt(tops, 9.9)).toBe(0);
    expect(sectionAt(tops, 10)).toBe(1);
    expect(sectionAt(tops, 50)).toBe(2);
  });

  it("names none above the first section", () => {
    expect(sectionAt([40, 100], 1)).toBe(-1);
  });
});

describe("wheelPixels", () => {
  it("counts a pixel wheel as it is", () => {
    expect(wheelPixels(30, 0, 400)).toBe(30);
  });

  it("counts a line wheel as 40 pixels a line, and a page wheel as a view", () => {
    expect(wheelPixels(3, 1, 400)).toBe(120);
    expect(wheelPixels(-1, 2, 400)).toBe(-400);
  });

  it("counts an unknown mode as pixels", () => {
    expect(wheelPixels(7, 9, 400)).toBe(7);
  });
});

describe("sliderPercent", () => {
  it("is how far down the log the view is", () => {
    expect(sliderPercent(0, 1000)).toBe(0);
    expect(sliderPercent(250, 1000)).toBe(25);
    expect(sliderPercent(1000, 1000)).toBe(100);
  });

  it("is the whole of a log that fits", () => {
    expect(sliderPercent(0, 0)).toBe(100);
  });
});

describe("the map's scale and scroll", () => {
  const COLUMN = 300;
  const view = (height: number) => ({ height, view: 500 });

  it("draws a log pixel as a tenth of a map pixel, whatever the column", () => {
    expect(MAP_SCALE).toBe(0.1);
    expect(mapView(view(1_000), 100, 800).top).toBeCloseTo(10);
  });

  it("sits a short conversation at the top, nothing scrolled, blank below", () => {
    const short = view(1_500);
    expect(mapView(short, 0, COLUMN).shift).toBe(0);
    expect(mapView(short, 1_000, COLUMN)).toEqual({ height: 50, shift: 0, top: 100 });
  });

  it("holds a long conversation at its top, middle and bottom with the cursor on screen", () => {
    const long = view(10_500);
    const max = 10_000;
    const top = mapView(long, 0, COLUMN);
    expect(top).toEqual({ height: 50, shift: 0, top: 0 });
    const middle = mapView(long, max / 2, COLUMN);
    expect(middle.shift).toBeCloseTo(((max * 0.1 + 50 - COLUMN) * 1) / 2);
    expect(middle.top).toBeCloseTo((COLUMN - 50) / 2);
    const bottom = mapView(long, max, COLUMN);
    expect(bottom.top).toBeCloseTo(COLUMN - 50);
    expect(bottom.shift).toBeCloseTo(max * 0.1 + 50 - COLUMN);
  });

  it("keeps the cursor at least 24 px tall", () => {
    expect(mapView({ height: 2_000, view: 100 }, 0, COLUMN).height).toBe(CURSOR_MIN);
  });

  it("keeps the view where it is when older rows load above: the same ratio, a taller map", () => {
    // Loading older rows grows the log and the scroll by the same amount; the cursor stays inside the column.
    const before = mapView(view(10_500), 10_000, COLUMN);
    const after = mapView(view(20_500), 20_000, COLUMN);
    expect(after.top).toBeCloseTo(before.top);
    expect(after.shift).toBeGreaterThan(before.shift);
  });

  it("maps a dragged cursor back to the scroll that put it there, scrolled or not", () => {
    for (const height of [1_500, 10_500]) {
      for (const scrollTop of [0, 300, height - 500]) {
        const at = mapView(view(height), scrollTop, COLUMN);
        expect(scrollForCursor(view(height), at.top, COLUMN)).toBeCloseTo(scrollTop);
      }
    }
    expect(scrollForCursor(view(10_500), -40, COLUMN)).toBe(0);
    expect(scrollForCursor(view(10_500), 999, COLUMN)).toBe(10_000);
  });

  it("centres the log on the map point pressed, shifted map included", () => {
    expect(scrollForPoint(view(10_500), 100, 0)).toBe(750);
    expect(scrollForPoint(view(10_500), 100, 200)).toBe(2_750);
    expect(scrollForPoint(view(10_500), 0, 0)).toBe(0);
  });
});

describe("mapFillsColumn", () => {
  it("counts the scroll range at the map's scale and the cursor, so a map as tall as the column fills it", () => {
    // 7 000 px of scroll range is 700 map px, a 700 px view a 70 px cursor: 770 px.
    expect(mapFillsColumn({ height: 7_700, view: 700 }, 770)).toBe(true);
    expect(mapFillsColumn({ height: 7_699, view: 700 }, 770)).toBe(false);
  });

  it("counts the cursor at its least height for a log that fits its view", () => {
    expect(mapFillsColumn({ height: 100, view: 100 }, CURSOR_MIN)).toBe(true);
    expect(mapFillsColumn({ height: 100, view: 100 }, CURSOR_MIN + 1)).toBe(false);
  });
});
