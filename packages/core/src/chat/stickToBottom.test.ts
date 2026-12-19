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

  it("keeps following through a nudge up within the threshold", () => {
    expect(followsAfterScroll(true, END, at(END - (STICK_THRESHOLD - 2)), true)).toBe(true);
  });

  it("resumes once a scroll down reaches the end, or within the threshold of it", () => {
    expect(followsAfterScroll(false, 900, at(END), true)).toBe(true);
    expect(followsAfterScroll(false, 900, at(END - STICK_THRESHOLD), false)).toBe(true);
  });

  it("reads subpixel jitter as no move", () => {
    expect(followsAfterScroll(true, 1200.3, at(1200), true)).toBe(true);
  });
});
