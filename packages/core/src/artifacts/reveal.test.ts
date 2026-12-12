// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { consumeReveal, REVEAL_WAIT_MS, revealArtifact, useReveal } from "./reveal";

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("a reveal request", () => {
  it("waits for its artifact's panel, and is gone once taken", () => {
    const mine = renderHook(() => useReveal("art-1"));
    const other = renderHook(() => useReveal("art-2"));
    act(() => revealArtifact("art-1", "#plans"));
    expect(mine.result.current).toMatchObject({ id: "art-1", selector: "#plans" });
    expect(other.result.current).toBeNull();
    act(() => consumeReveal(mine.result.current?.seq ?? 0));
    expect(mine.result.current).toBeNull();
  });

  it("expires when no page took it, so a part is never shown for a chip pressed long before", () => {
    const { result } = renderHook(() => useReveal("art-1"));
    act(() => revealArtifact("art-1", "#plans"));
    act(() => vi.advanceTimersByTime(REVEAL_WAIT_MS - 1));
    expect(result.current).not.toBeNull();
    act(() => vi.advanceTimersByTime(1));
    expect(result.current).toBeNull();
  });

  it("does not let an earlier request's clock expire a later one", () => {
    const { result } = renderHook(() => useReveal("art-1"));
    act(() => revealArtifact("art-1", "#a"));
    act(() => vi.advanceTimersByTime(REVEAL_WAIT_MS - 100));
    act(() => revealArtifact("art-1", "#b"));
    act(() => vi.advanceTimersByTime(100));
    expect(result.current?.selector).toBe("#b");
  });
});
