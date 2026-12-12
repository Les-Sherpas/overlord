import { describe, expect, it } from "vitest";
import { fitRatio, isDoubleTap, isSwipeDown, zoomAbout, zoomLabel, zoomTarget } from "./gestures";

describe("isSwipeDown", () => {
  const start = { x: 100, y: 100 };

  it("is a long enough move down, more down than across, on a picture at fit", () => {
    expect(isSwipeDown(start, { x: 110, y: 180 }, 1)).toBe(true);
    expect(isSwipeDown(start, { x: 100, y: 179 }, 1)).toBe(false);
    expect(isSwipeDown(start, { x: 190, y: 185 }, 1)).toBe(false);
    expect(isSwipeDown(start, { x: 100, y: 20 }, 1)).toBe(false);
  });

  it("is not one on a zoomed picture, which the swipe pans", () => {
    expect(isSwipeDown(start, { x: 100, y: 200 }, 1.01)).toBe(true);
    expect(isSwipeDown(start, { x: 100, y: 200 }, 1.02)).toBe(false);
  });

  it("is not one for a touch whose start was never seen", () => {
    expect(isSwipeDown(null, { x: 100, y: 200 }, 1)).toBe(false);
  });
});

describe("isDoubleTap", () => {
  const last = { t: 1000, x: 50, y: 50 };

  it("is a second tap soon and near enough after the first", () => {
    expect(isDoubleTap(last, { x: 60, y: 60 }, 1299)).toBe(true);
    expect(isDoubleTap(last, { x: 60, y: 60 }, 1300)).toBe(false);
    expect(isDoubleTap(last, { x: 50 + 30, y: 50 }, 1100)).toBe(false);
    expect(isDoubleTap(last, { x: 50 + 29, y: 50 }, 1100)).toBe(true);
  });

  it("is not one with no tap before it", () => {
    expect(isDoubleTap(null, { x: 50, y: 50 }, 1000)).toBe(false);
  });
});

describe("zoomTarget", () => {
  it("is the picture's true size, up to 4×", () => {
    expect(zoomTarget(0.5)).toBe(2);
    expect(zoomTarget(0.4)).toBe(2.5);
    expect(zoomTarget(0.1)).toBe(4);
  });

  it("is 2× where true size is hardly more than fit", () => {
    expect(zoomTarget(1)).toBe(2);
    expect(zoomTarget(0.81)).toBe(2);
    expect(zoomTarget(0.8)).toBe(1.25);
  });
});

describe("zoomAbout", () => {
  it("keeps the point under the finger where it is", () => {
    expect(zoomAbout({ x: 0, y: 0 }, 1, 2, { x: 200, y: 120 })).toEqual({ x: -200, y: -120 });
  });

  it("starts from where the picture was already panned and scaled", () => {
    expect(zoomAbout({ x: -100, y: -50 }, 2, 4, { x: 100, y: 100 })).toEqual({ x: -300, y: -200 });
  });
});

describe("fitRatio", () => {
  it("fits the whole picture, aspect kept, and is 0 until both sizes are known", () => {
    expect(fitRatio({ h: 100, w: 400 }, { h: 300, w: 800 })).toBe(2);
    expect(fitRatio({ h: 400, w: 100 }, { h: 200, w: 800 })).toBe(0.5);
    expect(fitRatio(null, { h: 200, w: 800 })).toBe(0);
    expect(fitRatio({ h: 400, w: 100 }, { h: 0, w: 0 })).toBe(0);
  });
});

describe("zoomLabel", () => {
  it("says Fit at the fitted size, else the true-size percentage", () => {
    expect(zoomLabel(1, 0.5)).toBe("Fit");
    expect(zoomLabel(1.01, 0.5)).toBe("Fit");
    expect(zoomLabel(2, 0.5)).toBe("100 %");
    expect(zoomLabel(3, 0.333)).toBe("100 %");
  });
});
