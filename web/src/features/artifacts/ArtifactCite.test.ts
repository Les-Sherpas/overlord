import { describe, expect, it } from "vitest";
import { stand } from "./ArtifactCite";

const HEIGHT = 600;
const ROOM = 120;

describe("stand", () => {
  it("puts the popover under the part when it fits", () => {
    expect(stand(100, 130, HEIGHT, ROOM)).toEqual({ top: 136 });
  });

  it("puts it above the part when there is no room below", () => {
    expect(stand(500, 560, HEIGHT, ROOM)).toEqual({ bottom: 106 });
  });

  it("keeps it inside the frame for a part taller than the frame, whichever way it is clipped", () => {
    for (const [top, bottom] of [
      [-200, 900],
      [0, 600],
      [-50, 700],
      [30, 900],
    ] as const) {
      const place = stand(top, bottom, HEIGHT, ROOM);
      expect(place.top).toBeUndefined();
      expect(place.bottom).toBeGreaterThanOrEqual(6);
      expect(HEIGHT - (place.bottom as number) - ROOM).toBeGreaterThanOrEqual(6);
    }
  });

  it("measures from the visible part of a part that starts above the frame", () => {
    expect(stand(-300, 40, HEIGHT, ROOM)).toEqual({ top: 46 });
    expect(stand(-300, 580, HEIGHT, ROOM)).toEqual({ bottom: 26 });
  });

  it("falls back under the part while the frame's height is unknown", () => {
    expect(stand(10, 40, 0, ROOM)).toEqual({ top: 46 });
  });
});
