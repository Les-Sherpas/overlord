import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useLogLayout, useScrollTop } from "./measureLog";

const FRAME_MS = 20;

let resized: () => void;
let observed: Element[];
let disconnected: number;

beforeEach(() => {
  vi.useFakeTimers();
  observed = [];
  disconnected = 0;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(changed: () => void) {
        resized = changed;
      }
      observe(el: Element) {
        observed.push(el);
      }
      disconnect() {
        disconnected += 1;
      }
    },
  );
});

afterEach(() => vi.useRealTimers());

function place(el: Element, box: Partial<DOMRect>) {
  vi.spyOn(el, "getBoundingClientRect").mockReturnValue({
    height: 0,
    left: 0,
    top: 0,
    ...box,
  } as DOMRect);
}

/** A log whose frame starts at y=100, with `rows` (key, top, height) and a first child 40px in from the left. */
function logOf(rows: readonly (readonly [string, number, number])[]) {
  const log = document.createElement("div");
  place(log, { left: 10, top: 100 });
  Object.defineProperty(log, "scrollHeight", { configurable: true, value: 2000 });
  Object.defineProperty(log, "clientHeight", { configurable: true, value: 500 });
  log.scrollTop = 0;
  const column = document.createElement("div");
  place(column, { left: 50 });
  log.append(column);
  for (const [key, top, height] of rows) {
    const row = document.createElement("div");
    row.dataset["navKey"] = key;
    place(row, { height, top: 100 + top });
    column.append(row);
  }
  return { log, ref: { current: log } };
}

describe("useLogLayout", () => {
  it("measures every anchored row's box, the log's heights and the gutter before the reading column, in the next frame", () => {
    const { ref } = logOf([
      ["a", 0, 50],
      ["b", 50, 80],
    ]);
    const { result } = renderHook(() => useLogLayout(ref, "v1", false));
    expect(result.current.view).toBe(0);
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current.boxes).toEqual(
      new Map([
        ["a", { height: 50, top: 0 }],
        ["b", { height: 80, top: 50 }],
      ]),
    );
    expect(result.current).toMatchObject({ gutter: 40, height: 2000, view: 500 });
  });

  it("adds the scroll to a row's place, so a box is where it sits in the whole log", () => {
    const { log, ref } = logOf([["a", 0, 50]]);
    log.scrollTop = 300;
    const { result } = renderHook(() => useLogLayout(ref, "v1", false));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current.boxes.get("a")).toEqual({ height: 50, top: 300 });
  });

  it("measures again when the log or one of its rows changes size, keeping what did not move", () => {
    const { ref } = logOf([["a", 0, 50]]);
    const { result } = renderHook(() => useLogLayout(ref, "v1", false));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    const first = result.current;
    act(() => {
      resized();
      vi.advanceTimersByTime(FRAME_MS);
    });
    expect(result.current).toBe(first);
    const row = ref.current.querySelector("[data-nav-key]") as Element;
    place(row, { height: 90, top: 100 });
    act(() => {
      resized();
      vi.advanceTimersByTime(FRAME_MS);
    });
    expect(result.current.boxes.get("a")).toEqual({ height: 90, top: 0 });
  });

  it("watches the log and each child, and lets go of them when the log goes", () => {
    const { log, ref } = logOf([]);
    const { unmount } = renderHook(() => useLogLayout(ref, "v1", false));
    expect(observed).toEqual([log, ...log.children]);
    unmount();
    expect(disconnected).toBe(1);
  });

  it("measures nothing while there is no log", () => {
    const { result } = renderHook(() => useLogLayout({ current: null }, "v1", false));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current.view).toBe(0);
    expect(observed).toEqual([]);
  });
});

describe("useScrollTop", () => {
  it("reads the log's scroll once a frame while it scrolls, and not after the log goes", () => {
    const { log, ref } = logOf([]);
    const { result, unmount } = renderHook(() => useScrollTop(ref));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current).toBe(0);
    log.scrollTop = 240;
    log.dispatchEvent(new Event("scroll"));
    log.scrollTop = 260;
    log.dispatchEvent(new Event("scroll"));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current).toBe(260);
    unmount();
    log.scrollTop = 500;
    log.dispatchEvent(new Event("scroll"));
    act(() => vi.advanceTimersByTime(FRAME_MS));
    expect(result.current).toBe(260);
  });

  it("stays at the top while there is no log", () => {
    const { result } = renderHook(() => useScrollTop({ current: null }));
    expect(result.current).toBe(0);
  });
});
