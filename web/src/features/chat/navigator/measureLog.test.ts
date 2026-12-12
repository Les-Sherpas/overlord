import { afterEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { jumpTo } from "./measureLog";

describe("jumpTo", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  /** A log whose row `key` sits `at` px below its top, the log itself scrolled `scrolled`. */
  function logWith(key: string, at: number, scrolled: number) {
    const log = document.createElement("div");
    const row = document.createElement("div");
    row.dataset["navKey"] = key;
    log.append(row);
    log.scrollTop = scrolled;
    log.scrollTo = vi.fn();
    vi.spyOn(log, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100, 600, 400));
    vi.spyOn(row, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100 + at, 600, 50));
    return { log, row };
  }

  it("scrolls to the row with the log's padding left above it, smoothly", () => {
    stubMatchMedia(false);
    const { log } = logWith("a", 300, 200);
    jumpTo(log, "a");
    expect(log.scrollTo).toHaveBeenCalledExactlyOnceWith({ behavior: "smooth", top: 476 });
  });

  it("scrolls at once for one who asked for less motion", () => {
    stubMatchMedia(true);
    const { log } = logWith("a", 300, 0);
    jumpTo(log, "a");
    expect(log.scrollTo).toHaveBeenCalledExactlyOnceWith({ behavior: "auto", top: 276 });
  });

  it("never scrolls above the top of the log", () => {
    stubMatchMedia(false);
    const { log } = logWith("a", 10, 0);
    jumpTo(log, "a");
    expect(log.scrollTo).toHaveBeenCalledExactlyOnceWith({ behavior: "smooth", top: 0 });
  });

  it("tints the row for a moment, then lets it go", () => {
    stubMatchMedia(false);
    vi.useFakeTimers();
    const { log, row } = logWith("a", 300, 0);
    jumpTo(log, "a");
    expect(row.dataset["flash"]).toBe("");
    vi.advanceTimersByTime(1599);
    expect(row.dataset["flash"]).toBe("");
    vi.advanceTimersByTime(1);
    expect(row.dataset["flash"]).toBeUndefined();
  });

  it("does nothing for a row the log does not hold", () => {
    stubMatchMedia(false);
    const { log } = logWith("a", 300, 0);
    jumpTo(log, "gone");
    expect(log.scrollTo).not.toHaveBeenCalled();
  });
});
