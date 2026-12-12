// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { PredictionView } from "./useComposerPrediction";
import { useGhost } from "./useGhost";

function view(choices: readonly string[] | null): PredictionView {
  return { accepted: vi.fn(), choices, shown: vi.fn() };
}

const OPEN = { empty: true, open: true };

describe("the ghost text of omp's offer", () => {
  it("is the first choice in an empty box that takes input, and is reported shown once", () => {
    const offer = view(["run the tests", "show the diff"]);
    const { result, rerender } = renderHook(({ box }) => useGhost(offer, box), {
      initialProps: { box: OPEN },
    });
    expect(result.current.text).toBe("run the tests");
    rerender({ box: OPEN });
    expect(offer.shown).toHaveBeenCalledTimes(1);
  });

  it("shows nothing while a turn runs or the box cannot take input, and nothing was reported", () => {
    const offer = view(["run the tests"]);
    const { result } = renderHook(() => useGhost(offer, { empty: true, open: false }));
    expect(result.current.text).toBeNull();
    expect(offer.shown).not.toHaveBeenCalled();
  });

  it("shows nothing over a draft, and typing retires the offer even when the draft is deleted again", () => {
    const offer = view(["run the tests"]);
    const { result, rerender } = renderHook(({ box }) => useGhost(offer, box), {
      initialProps: { box: OPEN },
    });
    rerender({ box: { empty: false, open: true } });
    expect(result.current.text).toBeNull();
    rerender({ box: OPEN });
    expect(result.current.text).toBeNull();
  });

  it("is retired by a dismissal until omp proposes another, which is a new offer", () => {
    const first = view(["run the tests"]);
    const { result, rerender } = renderHook(({ offer }) => useGhost(offer, OPEN), {
      initialProps: { offer: first },
    });
    act(() => result.current.dismiss());
    expect(result.current.text).toBeNull();
    const next = view(["run the tests"]);
    rerender({ offer: next });
    expect(result.current.text).toBe("run the tests");
    expect(next.shown).toHaveBeenCalledTimes(1);
  });

  it("is taken once: the text goes to the caller and omp hears rank 0", () => {
    const offer = view(["  run the tests  "]);
    const { result } = renderHook(() => useGhost(offer, OPEN));
    expect(result.current.accept()).toBe("run the tests");
    expect(offer.accepted).toHaveBeenCalledWith(0);
  });

  it("takes nothing when none shows, and ignores a blank or absent offer", () => {
    const blank = view(["   "]);
    const none = renderHook(() => useGhost(undefined, OPEN));
    const empty = renderHook(() => useGhost(blank, OPEN));
    expect(none.result.current.text).toBeNull();
    expect(empty.result.current.text).toBeNull();
    expect(empty.result.current.accept()).toBeNull();
    expect(blank.accepted).not.toHaveBeenCalled();
    expect(blank.shown).not.toHaveBeenCalled();
  });
});
