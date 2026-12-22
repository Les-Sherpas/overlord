import { EMPTY_EDITOR } from "@overlord/core/chat/editor";
import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { SuggestionsAnchor } from "./Suggestions";
import { useSuggestionAnchor } from "./useSuggestionAnchor";

it("follows a textarea scroll, a pane resize and the available room below an open completion", () => {
  vi.useFakeTimers();
  const pane = document.createElement("div");
  const input = document.createElement("textarea");
  const suggestions = document.createElement("div");
  pane.append(input, suggestions);
  document.body.append(pane);
  let resizeInput: () => void = () => undefined;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(resize: () => void) {
        resizeInput = resize;
      }
      observe() {}
      disconnect() {}
    },
  );
  const width = vi.spyOn(input, "clientWidth", "get").mockReturnValue(500);
  vi.spyOn(input, "offsetHeight", "get").mockReturnValue(120);
  const top = vi.spyOn(input, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100));
  vi.spyOn(HTMLElement.prototype, "offsetLeft", "get").mockReturnValue(75);
  const markerTop = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockReturnValue(80);
  vi.stubGlobal("innerHeight", 800);
  input.style.lineHeight = "20px";
  input.value = "/rev";
  const ref = { current: input };
  const { result, rerender, unmount } = renderHook<
    SuggestionsAnchor | null,
    { trigger: number | null }
  >(({ trigger }) => useSuggestionAnchor(ref, trigger, EMPTY_EDITOR), {
    initialProps: { trigger: 0 },
  });
  const after = (change: () => void) => {
    act(() => {
      change();
      vi.advanceTimersToNextFrame();
    });
  };
  try {
    expect(result.current).toEqual({ left: 75, top: 104 });
    markerTop.mockClear();
    after(() => suggestions.dispatchEvent(new Event("scroll")));
    expect(markerTop).not.toHaveBeenCalled();

    after(() => {
      input.scrollTop = 35;
      input.dispatchEvent(new Event("scroll"));
    });
    expect(result.current).toEqual({ left: 75, top: 69 });
    expect(markerTop).toHaveBeenCalledOnce();

    markerTop.mockClear();
    after(() => {
      input.scrollTop = 55;
      input.dispatchEvent(new Event("scroll"));
      window.dispatchEvent(new Event("resize"));
    });
    expect(result.current).toEqual({ left: 75, top: 49 });
    expect(markerTop).toHaveBeenCalledOnce();

    width.mockReturnValue(400);
    after(() => resizeInput());
    expect(result.current).toEqual({ left: 40, top: 49 });

    vi.stubGlobal("innerHeight", 350);
    after(() => window.dispatchEvent(new Event("resize")));
    expect(result.current).toEqual({ bottom: 99, left: 40 });

    top.mockReturnValue(new DOMRect(0, 0));
    after(() => pane.dispatchEvent(new Event("scroll")));
    expect(result.current).toEqual({ left: 40, top: 49 });

    top.mockReturnValue(new DOMRect(0, 100));
    after(() => document.dispatchEvent(new Event("scroll")));
    expect(result.current).toEqual({ bottom: 99, left: 40 });

    rerender({ trigger: null });
    expect(result.current).toBeNull();
    markerTop.mockClear();
    after(() => window.dispatchEvent(new Event("resize")));
    expect(markerTop).not.toHaveBeenCalled();
  } finally {
    unmount();
    pane.remove();
    vi.useRealTimers();
  }
});
