import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { scrollBehavior, useReducedMotion } from "./motion";

describe("the reader's motion setting", () => {
  it("scrolls smoothly and reports full motion by default", () => {
    expect(scrollBehavior()).toBe("smooth");
    expect(renderHook(() => useReducedMotion()).result.current).toBe(false);
  });

  it("scrolls instantly and reports less motion for a reader who asked for it", () => {
    stubMatchMedia(true);
    expect(scrollBehavior()).toBe("auto");
    expect(renderHook(() => useReducedMotion()).result.current).toBe(true);
  });
});
