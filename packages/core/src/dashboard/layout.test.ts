import { describe, expect, it } from "vitest";
import {
  cellAt,
  collapsed,
  keyCard,
  type Layout,
  moveCard,
  overlaps,
  repair,
  resizeCard,
  rowsOfSize,
  sizeTo,
  stackOrder,
} from "./layout";

const TALL_TWO = () => ({ h: 2, w: 1 });

describe("repair", () => {
  it("puts new cards in the first free cell, left to right then down", () => {
    const layout = repair({}, ["tasks", "week", "merge"], TALL_TWO);
    expect(layout.tasks).toEqual({ col: 0, h: 2, row: 0, w: 1 });
    expect(layout.week).toEqual({ col: 1, h: 2, row: 0, w: 1 });
    expect(layout.merge).toEqual({ col: 0, h: 2, row: 2, w: 1 });
  });

  it("keeps a stored cell and frees the cell of a card that is gone", () => {
    const stored: Layout = {
      gone: { col: 0, h: 2, row: 0, w: 1 },
      week: { col: 1, h: 1, row: 4, w: 1 },
    };
    const layout = repair(stored, ["week", "tasks"], TALL_TWO);
    expect(layout.week).toEqual({ col: 1, h: 1, row: 4, w: 1 });
    expect(layout.tasks).toEqual({ col: 0, h: 2, row: 0, w: 1 });
    expect(layout.gone).toBeUndefined();
  });

  it("repairs a stored layout whose cards overlap: the earlier one keeps the cell", () => {
    const stored: Layout = {
      a: { col: 0, h: 2, row: 0, w: 2 },
      b: { col: 1, h: 1, row: 1, w: 1 },
    };
    const layout = repair(stored, ["a", "b"], () => ({ h: 1, w: 1 }));
    expect(layout.a).toEqual(stored.a);
    expect(overlaps(layout.a as never, layout.b as never)).toBe(false);
  });

  it("forces an out-of-grid stored cell back into two columns", () => {
    const layout = repair({ a: { col: 1, h: 1, row: 0, w: 2 } }, ["a"], TALL_TWO);
    expect(layout.a).toEqual({ col: 0, h: 1, row: 0, w: 2 });
  });
});

describe("moveCard", () => {
  const base: Layout = {
    a: { col: 0, h: 2, row: 0, w: 1 },
    b: { col: 1, h: 2, row: 0, w: 1 },
  };

  it("moves a card to a free cell", () => {
    expect(moveCard(base, "a", { col: 0, row: 3 }).a).toEqual({ col: 0, h: 2, row: 3, w: 1 });
  });

  it("pushes the card it lands on down, never changing its column", () => {
    const next = moveCard(base, "a", { col: 1, row: 0 });
    expect(next.a).toEqual({ col: 1, h: 2, row: 0, w: 1 });
    expect(next.b).toEqual({ col: 1, h: 2, row: 2, w: 1 });
  });

  it("clamps a wide card's column so it stays inside", () => {
    const wide: Layout = { a: { col: 0, h: 1, row: 0, w: 2 } };
    expect(moveCard(wide, "a", { col: 1, row: 1 }).a).toEqual({ col: 0, h: 1, row: 1, w: 2 });
  });

  it("returns the same layout for a move that changes nothing or names no card", () => {
    expect(moveCard(base, "a", { col: 0, row: 0 })).toBe(base);
    expect(moveCard(base, "zzz", { col: 1, row: 1 })).toBe(base);
  });
});

describe("resizeCard", () => {
  const base: Layout = {
    a: { col: 0, h: 1, row: 0, w: 1 },
    b: { col: 1, h: 1, row: 0, w: 1 },
  };

  it("grows into a neighbour and pushes it down", () => {
    const next = resizeCard(base, "a", { h: 1, w: 2 });
    expect(next.a).toEqual({ col: 0, h: 1, row: 0, w: 2 });
    expect(next.b).toEqual({ col: 1, h: 1, row: 1, w: 1 });
  });

  it("limits width to two columns and height to at least one row", () => {
    expect(resizeCard(base, "a", { h: 0, w: 5 }).a).toEqual({ col: 0, h: 1, row: 0, w: 2 });
  });

  it("slides a right-hand card left when it widens", () => {
    expect(resizeCard(base, "b", { h: 1, w: 2 }).b).toMatchObject({ col: 0, w: 2 });
  });
});

describe("keyboard", () => {
  const base: Layout = { a: { col: 0, h: 2, row: 1, w: 1 } };

  it("arrows move one cell and stop at the left edge and the top", () => {
    expect(keyCard(base, "a", "ArrowRight", false).a).toMatchObject({ col: 1, row: 1 });
    expect(keyCard(base, "a", "ArrowLeft", false)).toBe(base);
    expect(keyCard(base, "a", "ArrowUp", false).a).toMatchObject({ row: 0 });
    expect(keyCard(base, "a", "ArrowDown", false).a).toMatchObject({ row: 2 });
  });

  it("shift+arrows resize by one cell", () => {
    expect(keyCard(base, "a", "ArrowRight", true).a).toMatchObject({ h: 2, w: 2 });
    expect(keyCard(base, "a", "ArrowDown", true).a).toMatchObject({ h: 3, w: 1 });
    expect(keyCard(base, "a", "ArrowUp", true).a).toMatchObject({ h: 1, w: 1 });
    expect(keyCard(keyCard(base, "a", "ArrowUp", true), "a", "ArrowUp", true).a).toMatchObject({
      h: 1,
    });
  });
});

describe("one column", () => {
  it("collapses a dock under 28rem, whatever the root font size", () => {
    expect(collapsed(447, 16)).toBe(true);
    expect(collapsed(448, 16)).toBe(false);
    expect(collapsed(448, 20)).toBe(true);
  });

  it("stacks the cards in reading order", () => {
    const layout: Layout = {
      c: { col: 0, h: 1, row: 2, w: 1 },
      a: { col: 1, h: 1, row: 0, w: 1 },
      b: { col: 0, h: 1, row: 0, w: 1 },
    };
    expect(stackOrder(layout)).toEqual(["b", "a", "c"]);
  });
});

describe("pointer geometry", () => {
  const grid = { gap: 8, unit: 96, width: 408 };

  it("finds the cell under the pointer, clamped to the grid", () => {
    expect(cellAt({ x: 10, y: 10 }, grid)).toEqual({ col: 0, row: 0 });
    expect(cellAt({ x: 300, y: 210 }, grid)).toEqual({ col: 1, row: 2 });
    expect(cellAt({ x: 9999, y: -50 }, grid)).toEqual({ col: 1, row: 0 });
  });

  it("sizes a card by the cell its corner is dragged into", () => {
    const cell = { col: 0, h: 1, row: 1, w: 1 };
    expect(sizeTo(cell, { x: 300, y: 330 }, grid)).toEqual({ h: 3, w: 2 });
  });
});

describe("plugin card sizes", () => {
  it("maps s, m, l to 1, 2, 3 rows", () => {
    expect([rowsOfSize("s"), rowsOfSize("m"), rowsOfSize("l"), rowsOfSize(undefined)]).toEqual([
      1, 2, 3, 1,
    ]);
  });
});
