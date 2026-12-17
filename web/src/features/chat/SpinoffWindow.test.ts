import { describe, expect, test } from "vitest";
import { kept, openingBox } from "./SpinoffWindow";

const FRAME = { height: 600, width: 900 };

describe("the spin-off window's box", () => {
  test("opens at the frame's right edge, under 40% of its width, inside it", () => {
    const box = openingBox(FRAME);
    expect(box.w).toBeLessThanOrEqual(FRAME.width * 0.4);
    expect(box.x + box.w).toBeLessThanOrEqual(FRAME.width);
    expect(box.y + box.h).toBeLessThanOrEqual(FRAME.height);
  });

  test("never leaves the frame, which ends above the composer", () => {
    const box = kept({ h: 300, w: 300, x: 5000, y: 5000 }, FRAME);
    expect(box.x + box.w).toBe(FRAME.width);
    expect(box.y + box.h).toBe(FRAME.height);
    const low = kept({ h: 300, w: 300, x: -50, y: -50 }, FRAME);
    expect([low.x, low.y]).toEqual([0, 0]);
  });

  test("is not resized past the frame", () => {
    const box = kept({ h: 9000, w: 9000, x: 0, y: 0 }, FRAME);
    expect([box.w, box.h]).toEqual([FRAME.width, FRAME.height]);
  });
});
