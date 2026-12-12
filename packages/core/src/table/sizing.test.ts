import { describe, expect, it } from "vitest";
import { clampSize, fitSizes, type SizedColumn } from "./sizing";

const COLUMNS: readonly SizedColumn[] = [
  { id: "id", max: 160, min: 40, resizable: true, size: 80 },
  { id: "status", max: 400, min: 100, resizable: true, size: 300 },
  { id: "menu", max: 56, min: 56, resizable: false, size: 56 },
];

describe("fitSizes", () => {
  it("draws every column as held when they fit, or before the table is measured", () => {
    expect(fitSizes(COLUMNS, 1000)).toEqual({ id: 80, menu: 56, status: 300 });
    expect(fitSizes(COLUMNS, null)).toEqual({ id: 80, menu: 56, status: 300 });
  });

  it("past the room shrinks the resizable columns in proportion to what they hold above their floor", () => {
    // 336 px for 436 held: 100 to give back from 240 of slack (40 + 200).
    const drawn = fitSizes(COLUMNS, 336);
    expect(drawn.menu).toBe(56);
    expect(drawn.id).toBe(63);
    expect(drawn.status).toBe(216);
    expect((drawn.id ?? 0) + (drawn.status ?? 0) + (drawn.menu ?? 0)).toBeLessThanOrEqual(336);
  });

  it("never draws a column under its floor, whatever the room", () => {
    expect(fitSizes(COLUMNS, 10)).toEqual({ id: 40, menu: 56, status: 100 });
  });
});

describe("clampSize", () => {
  const layout = { columns: COLUMNS, drawn: fitSizes(COLUMNS, 600), room: 600 };

  it("keeps a resize within the column's bounds", () => {
    expect(clampSize(layout, "id", 10)).toBe(40);
    expect(clampSize(layout, "id", 500)).toBe(160);
    expect(clampSize(layout, "id", 120.4)).toBe(120);
  });

  it("stops a resize where the other columns leave no room", () => {
    // 600 less the others' 80 + 56.
    expect(clampSize(layout, "status", 1000)).toBe(400);
    expect(clampSize({ ...layout, room: 500 }, "status", 1000)).toBe(364);
  });
});
