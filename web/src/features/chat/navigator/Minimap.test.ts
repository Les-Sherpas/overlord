import { describe, expect, it } from "vitest";
import { grabOffset, sectionAt, sliderPercent, sliderStep, wheelPixels } from "./Minimap";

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

describe("grabOffset", () => {
  it("keeps the box where it was taken when pressed on it", () => {
    expect(grabOffset(130, 100, 60)).toBe(30);
    expect(grabOffset(100, 100, 60)).toBe(0);
    expect(grabOffset(160, 100, 60)).toBe(60);
  });

  it("takes the box by its middle when pressed anywhere else", () => {
    expect(grabOffset(99, 100, 60)).toBe(30);
    expect(grabOffset(161, 100, 60)).toBe(30);
  });
});

describe("sectionAt", () => {
  const tops = [0, 100, 250];

  it("names the last section that starts at or above the pixel, scaled to the log", () => {
    expect(sectionAt(tops, 0, 1)).toBe(0);
    expect(sectionAt(tops, 99, 1)).toBe(0);
    expect(sectionAt(tops, 100, 1)).toBe(1);
    expect(sectionAt(tops, 500, 1)).toBe(2);
    // Drawn at half size, a map pixel is two log pixels.
    expect(sectionAt(tops, 60, 0.5)).toBe(1);
  });

  it("names none above the first section", () => {
    expect(sectionAt([40, 100], 10, 1)).toBe(-1);
  });

  it("reads a map not yet scaled as one to one", () => {
    expect(sectionAt(tops, 120, 0)).toBe(1);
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
