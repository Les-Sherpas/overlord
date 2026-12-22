import { describe, expect, it } from "vitest";
import {
  cellAt,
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
    const { visible: layout } = repair({}, ["tasks", "week", "merge"], TALL_TWO);
    expect(layout.tasks).toEqual({ col: 0, h: 2, row: 0, w: 1 });
    expect(layout.week).toEqual({ col: 1, h: 2, row: 0, w: 1 });
    expect(layout.merge).toEqual({ col: 0, h: 2, row: 2, w: 1 });
  });

  it("keeps a stored cell and frees the cell of a card that is gone", () => {
    const stored: Layout = {
      gone: { col: 0, h: 2, row: 0, w: 1 },
      week: { col: 1, h: 1, row: 4, w: 1 },
    };
    const { visible: layout } = repair(stored, ["week", "tasks"], TALL_TWO);
    expect(layout.week).toEqual({ col: 1, h: 1, row: 4, w: 1 });
    expect(layout.tasks).toEqual({ col: 0, h: 2, row: 0, w: 1 });
    expect(layout.gone).toBeUndefined();
  });

  it("places new and overlapping visible cards around a reserved rectangle", () => {
    const reserved = [{ col: 0, h: 2, row: 0, w: 1 }];
    const stored = { week: { col: 0, h: 1, row: 1, w: 1 } };
    expect(repair(stored, ["week", "merge"], TALL_TWO, reserved).visible).toEqual({
      merge: { col: 0, h: 2, row: 2, w: 1 },
      week: { col: 1, h: 2, row: 0, w: 1 },
    });
  });

  it("can start a card at row 999, but reports a card that would have to start below it", () => {
    const reserved = Array.from({ length: 42 }, (_, index) => ({
      col: 0,
      h: index === 41 ? 15 : 24,
      row: 24 * index,
      w: 2,
    }));
    expect(repair({}, ["a", "b"], () => ({ h: 2, w: 2 }), reserved)).toEqual({
      unplaced: ["b"],
      visible: { a: { col: 0, h: 2, row: 999, w: 2 } },
    });
  });

  it("holds an entry for a saved card that has nowhere to fit", () => {
    const reserved = [
      ...Array.from({ length: 42 }, (_, i) => ({ col: 0, h: 24, row: 24 * i, w: 1 })),
      ...Array.from({ length: 57 }, (_, row) => ({ col: 1, h: 1, row, w: 1 })),
    ];
    const saved = { col: 0, h: 1, row: 999, w: 2 };
    const defaults = (ref: string) => ({ h: 1, w: ref === "saved" ? 2 : 1 });
    const refs = ["saved", "new"];

    expect(repair({ saved }, refs, defaults, reserved)).toEqual({
      unplaced: refs,
      visible: {},
    });
    expect(repair({}, refs, defaults, reserved).visible.new).toEqual({
      col: 1,
      h: 1,
      row: 57,
      w: 1,
    });
  });

  it("repairs a stored layout whose cards overlap: the earlier one keeps the cell", () => {
    const stored: Layout = {
      a: { col: 0, h: 2, row: 0, w: 2 },
      b: { col: 1, h: 1, row: 1, w: 1 },
    };
    const { visible: layout } = repair(stored, ["a", "b"], () => ({ h: 1, w: 1 }));
    expect(layout.a).toEqual(stored.a);
    expect(overlaps(layout.a as never, layout.b as never)).toBe(false);
  });

  it("forces an out-of-grid stored cell back into two columns", () => {
    const { visible: layout } = repair({ a: { col: 1, h: 1, row: 0, w: 2 } }, ["a"], TALL_TWO);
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

  it("does not grow into a reserved card, including a width change from the right", () => {
    const layout = { b: { col: 1, h: 1, row: 0, w: 1 } };
    expect(resizeCard(layout, "b", { h: 1, w: 2 }, [{ col: 0, h: 1, row: 0, w: 1 }])).toBe(layout);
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
    expect(keyCard(base, "a", "ArrowRight").a).toMatchObject({ col: 1, row: 1 });
    expect(keyCard(base, "a", "ArrowLeft")).toBe(base);
    expect(keyCard(base, "a", "ArrowUp").a).toMatchObject({ row: 0 });
    expect(keyCard(base, "a", "ArrowDown").a).toMatchObject({ row: 2 });
  });

  it("skips gaps too short for the card between successive reservations", () => {
    const layout = { a: { col: 0, h: 2, row: 0, w: 2 } };
    const reserved = [
      { col: 0, h: 2, row: 2, w: 2 },
      { col: 0, h: 2, row: 5, w: 2 },
    ];
    const below = keyCard(layout, "a", "ArrowDown", { reserved });
    expect(below.a).toEqual({ ...layout.a, row: 7 });
    expect(keyCard(below, "a", "ArrowUp", { reserved })).toEqual(layout);
  });

  it("shift+arrows resize by one cell", () => {
    const resize = { resize: true };
    expect(keyCard(base, "a", "ArrowRight", resize).a).toMatchObject({ h: 2, w: 2 });
    expect(keyCard(base, "a", "ArrowDown", resize).a).toMatchObject({ h: 3, w: 1 });
    const shrunk = keyCard(base, "a", "ArrowUp", resize);
    expect(shrunk.a).toMatchObject({ h: 1, w: 1 });
    expect(keyCard(shrunk, "a", "ArrowUp", resize)).toBe(shrunk);
  });
});

describe("stack order", () => {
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
