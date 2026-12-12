import { describe, expect, it } from "vitest";
import { type Box, fluidGutter, type LogLayout, settle } from "./layout";

function layoutOf(
  boxes: readonly (readonly [string, Box])[],
  over: Partial<Omit<LogLayout, "boxes">> = {},
): LogLayout {
  return { boxes: new Map(boxes), gutter: 10, height: 1000, view: 400, ...over };
}

const A: Box = { height: 50, top: 0 };
const B: Box = { height: 80, top: 50 };

describe("settle", () => {
  it("keeps the layout it had when nothing moved, so nothing redraws", () => {
    const prev = layoutOf([
      ["a", A],
      ["b", B],
    ]);
    const next = layoutOf([
      ["a", { ...A }],
      ["b", { ...B }],
    ]);
    expect(settle(prev, next)).toBe(prev);
  });

  it("keeps the boxes it had when only a height of the log changed", () => {
    const prev = layoutOf([["a", A]]);
    const next = layoutOf([["a", { ...A }]], { height: 1200 });
    const settled = settle(prev, next);
    expect(settled).not.toBe(prev);
    expect(settled.boxes).toBe(prev.boxes);
    expect(settled.height).toBe(1200);
    expect(settle(prev, layoutOf([["a", { ...A }]], { view: 300 })).view).toBe(300);
    expect(settle(prev, layoutOf([["a", { ...A }]], { gutter: 20 })).gutter).toBe(20);
  });

  it("takes the new boxes when a row moved, grew, came or went", () => {
    const prev = layoutOf([
      ["a", A],
      ["b", B],
    ]);
    const moved = layoutOf([
      ["a", A],
      ["b", { ...B, top: 60 }],
    ]);
    const grew = layoutOf([
      ["a", { ...A, height: 70 }],
      ["b", B],
    ]);
    const went = layoutOf([["a", A]]);
    const came = layoutOf([
      ["a", A],
      ["b", B],
      ["c", { height: 10, top: 130 }],
    ]);
    const renamed = layoutOf([
      ["a", A],
      ["c", B],
    ]);
    for (const next of [moved, grew, went, came, renamed]) {
      expect(settle(prev, next)).toBe(next);
    }
  });
});

describe("fluidGutter", () => {
  it("is the padding alone in a log no wider than the measure, and grows by half the room beyond it", () => {
    // 36 em of a 12 px font is 432 px.
    expect(fluidGutter(480, 24, 12)).toBe(24);
    expect(fluidGutter(432 + 48, 24, 12)).toBe(24);
    expect(fluidGutter(432 + 48 + 200, 24, 12)).toBe(124);
  });
});
