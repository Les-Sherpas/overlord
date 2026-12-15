import { describe, expect, it } from "vitest";
import { distanceFromBottom, followsAfterScroll, STICK_THRESHOLD } from "./stickToBottom";

/** A 400 px view over 2000 px of content, scrolled to `scrollTop`. */
const at = (scrollTop: number, scrollHeight = 2000) => ({
  clientHeight: 400,
  scrollHeight,
  scrollTop,
});
const END = 1600;

describe("distanceFromBottom", () => {
  it("is 0 at the end, the gap above it otherwise, and never negative past it", () => {
    expect(distanceFromBottom(at(END))).toBe(0);
    expect(distanceFromBottom(at(END - 120))).toBe(120);
    expect(distanceFromBottom(at(END + 3))).toBe(0);
  });
});

describe("followsAfterScroll", () => {
  it("stops following when the user scrolls up past the threshold", () => {
    expect(followsAfterScroll(true, END, at(END - 40), true)).toBe(false);
  });

  it("keeps following when the browser moves the view up a pixel as the end runs on in the same frame", () => {
    // Seen in Chromium while a reply streams: the view pinned at 1600, the next scroll event reads 1599 over 28 px more.
    expect(followsAfterScroll(true, END, at(END - 1, 2028), false)).toBe(true);
  });

  it("keeps following through any scroll away from the end the user did not make", () => {
    expect(followsAfterScroll(true, END, at(300), false)).toBe(true);
  });

  it("keeps following through a nudge up within the threshold", () => {
    expect(followsAfterScroll(true, END, at(END - (STICK_THRESHOLD - 2)), true)).toBe(true);
  });

  it("keeps following when rows collapse and the browser clamps the view up to the new end", () => {
    // Content shrank by 300 px: the view, at the old end, is pulled up to the new one.
    expect(followsAfterScroll(true, END, at(END - 300, 1700), false)).toBe(true);
  });

  it("does not resume on a clamp or a nudge up while stopped", () => {
    expect(followsAfterScroll(false, END, at(END - 300, 1700), false)).toBe(false);
    expect(followsAfterScroll(false, END, at(END - 2), true)).toBe(false);
  });

  it("resumes once a scroll down reaches the end, or within the threshold of it", () => {
    expect(followsAfterScroll(false, 900, at(END), true)).toBe(true);
    expect(followsAfterScroll(false, 900, at(END - STICK_THRESHOLD), false)).toBe(true);
  });

  it("stays stopped on a scroll down that does not reach the end", () => {
    expect(followsAfterScroll(false, 900, at(1200), true)).toBe(false);
  });

  it("keeps following on a scroll event that moved down without reaching the end", () => {
    // Content grew between two frames: the view jumped down but the end ran further.
    expect(followsAfterScroll(true, 900, at(1200), true)).toBe(true);
  });

  it("reads subpixel jitter as no move", () => {
    expect(followsAfterScroll(true, 1200.3, at(1200), true)).toBe(true);
  });
});
