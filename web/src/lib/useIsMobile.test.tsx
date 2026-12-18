import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { useIsMobile } from "./useIsMobile";

describe("useIsMobile", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("falls back to the viewport width without matchMedia", () => {
    vi.stubGlobal("matchMedia", undefined);
    vi.stubGlobal("innerWidth", 500);
    expect(renderHook(() => useIsMobile()).result.current).toBe(true);
    vi.stubGlobal("innerWidth", 1024);
    expect(renderHook(() => useIsMobile()).result.current).toBe(false);
  });

  it("answers the media query when the browser has one", () => {
    vi.stubGlobal("innerWidth", 1024);
    stubMatchMedia(true);
    expect(renderHook(() => useIsMobile()).result.current).toBe(true);
  });

  it("re-renders when the query's answer changes", () => {
    let matches = false;
    const listeners = new Set<() => void>();
    vi.stubGlobal("matchMedia", (media: string) => ({
      addEventListener: (_: string, l: () => void) => listeners.add(l),
      matches,
      media,
      removeEventListener: (_: string, l: () => void) => listeners.delete(l),
    }));
    const { result } = renderHook(() => useIsMobile());
    expect(result.current).toBe(false);
    matches = true;
    act(() => {
      for (const l of listeners) l();
    });
    expect(result.current).toBe(true);
  });
});
