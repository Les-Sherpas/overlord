import type { NavKind, NavMark } from "@overlord/core/chat/navigator/entries";
import type { Box } from "@overlord/core/chat/navigator/layout";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Pen } from "@/test/pen";
import { drawLook, type Palette } from "./looks";

const PALETTE: Palette = {
  ink: "ink",
  kinds: {
    ask: "ask-colour",
    decision: "decision-colour",
    done: "done-colour",
    user: "user-colour",
    problem: "problem-colour",
    question: "question-colour",
    update: "update-colour",
  },
};
const WIDTH = 60;

function mark(key: string, kind: NavKind): NavMark {
  return { key, kind, section: 0 };
}

function draw(look: "blocks" | "code", marks: NavMark[], boxes: [string, Box][], pen = new Pen()) {
  drawLook(look, {
    boxes: new Map(boxes),
    column: 200,
    context: pen as unknown as CanvasRenderingContext2D,
    marks,
    offset: 0,
    palette: PALETTE,
    ratio: 1,
    scale: 0.5,
    width: WIDTH,
  });
  return pen;
}

beforeEach(() => {
  vi.stubGlobal(
    "Path2D",
    class {
      constructor(readonly d: string) {}
    },
  );
});

describe("the minimap looks", () => {
  it("clears the canvas first and leaves the alpha opaque for whoever draws next", () => {
    const pen = draw("blocks", [], []);
    expect(pen.cleared).toEqual([[0, 0, WIDTH, 200]]);
    expect(pen.globalAlpha).toBe(1);
  });

  it("draws nothing for a row the log has not measured", () => {
    const pen = draw("blocks", [mark("gone", "done")], []);
    expect(pen.rounded).toEqual([]);
    expect(pen.shapes).toEqual([]);
  });

  describe("blocks", () => {
    const marks = [mark("u", "user"), mark("d", "done"), mark("n", "update")];
    const boxes: [string, Box][] = [
      ["u", { height: 40, top: 0 }],
      ["d", { height: 40, top: 40 }],
      ["n", { height: 40, top: 80 }],
    ];

    it("draws one block a row, scaled to the column, yours tinted and indented, updates in neutral ink", () => {
      const { rounded } = draw("blocks", marks, boxes);
      expect(rounded.map((r) => [r.style, r.alpha])).toEqual([
        ["user-colour", 0.7],
        ["done-colour", 0.65],
        ["ink", 0.2],
      ]);
      // Rows sit at their scaled place: 0, 20, 40 px.
      expect(rounded.map((r) => r.y)).toEqual([0, 20, 40]);
      const [userDraw, done] = rounded;
      expect(userDraw?.x).toBeGreaterThan(done?.x ?? Number.POSITIVE_INFINITY);
    });

    it("draws a shape in the lane for a moment's kind, filled, and a ring for a question, none for the user or update", () => {
      const pen = draw(
        "blocks",
        [mark("a", "ask"), mark("q", "question"), mark("l", "user"), mark("n", "update")],
        [
          ["a", { height: 40, top: 0 }],
          ["q", { height: 40, top: 40 }],
          ["l", { height: 40, top: 80 }],
          ["n", { height: 40, top: 120 }],
        ],
      );
      expect(pen.shapes).toEqual([
        { alpha: 1, fn: "fill", style: "ask-colour" },
        { alpha: 1, fn: "stroke", style: "question-colour" },
      ]);
      // The lane is the map's right 8px: every shape is placed there, and no body block reaches into it.
      expect(pen.translations.map(([x]) => x)).toEqual([WIDTH - 8, WIDTH - 8]);
      for (const block of pen.rounded) {
        expect((block.x ?? 0) + block.w).toBeLessThanOrEqual(WIDTH - 8);
      }
    });
  });

  describe("code", () => {
    const tall: Box = { height: 80, top: 0 };

    it("washes the row of a moment in its colour and writes its lines over the wash", () => {
      const pen = draw("code", [mark("d", "done")], [["d", tall]]);
      const [wash, ...words] = pen.rects;
      expect(wash).toMatchObject({ alpha: 0.2, style: "done-colour", x: 0 });
      expect(wash?.w).toBe(WIDTH - 8 - 1);
      expect(words.length).toBeGreaterThan(0);
      expect(
        words.every((w) => w.style === "done-colour" && w.x >= 2 && w.x + w.w <= WIDTH - 8),
      ).toBe(true);
      expect(words[0]?.alpha).toBe(1);
      expect(words.at(-1)?.alpha).toBe(0.7);
    });

    it("writes an update as faint neutral lines with no wash, and the user's lines against the right edge", () => {
      const update = draw("code", [mark("n", "update")], [["n", tall]]);
      expect(update.rects.every((r) => r.style === "ink" && r.alpha === 0.4)).toBe(true);
      const userDraw = draw("code", [mark("u", "user")], [["u", tall]]);
      expect(userDraw.rects.every((r) => r.style === "user-colour" && r.alpha === 0.95)).toBe(true);
      const ends = userDraw.rects.map((r) => r.x + r.w);
      expect(Math.max(...ends)).toBeLessThanOrEqual(WIDTH - 2 + 1);
      expect(Math.min(...userDraw.rects.map((r) => r.x))).toBeGreaterThan(update.rects[0]?.x ?? 0);
    });

    it("draws the same lines for the same row on every redraw, and others for another row", () => {
      const once = draw("code", [mark("same", "update")], [["same", tall]]).rects;
      const again = draw("code", [mark("same", "update")], [["same", tall]]).rects;
      const other = draw("code", [mark("other", "update")], [["other", tall]]).rects;
      expect(again).toEqual(once);
      expect(other).not.toEqual(once);
    });
  });
});
