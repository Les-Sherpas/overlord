import { act, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useStickToBottom } from "./useStickToBottom";

/** The resize callbacks the hook registered: calling one is the browser reporting a size change. */
let resized: (() => void)[] = [];
/** The scroller's own height, which a band opening under it or the keyboard changes. */
const view = { px: 400 };

beforeEach(() => {
  resized = [];
  view.px = 400;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resized.push(callback);
      }
      observe() {}
      disconnect() {}
    },
  );
});

/** A `view.px` tall scroller over `height.px` of content, clamping its scrollTop as a browser does. */
function fakeScroller(el: HTMLElement, height: { px: number }) {
  let top = 0;
  const max = () => Math.max(0, height.px - view.px);
  Object.defineProperty(el, "clientHeight", { configurable: true, get: () => view.px });
  Object.defineProperty(el, "scrollHeight", { configurable: true, get: () => height.px });
  Object.defineProperty(el, "scrollTop", {
    configurable: true,
    get: () => top,
    set: (v: number) => {
      top = Math.min(max(), Math.max(0, v));
    },
  });
}

function Log({ height }: { readonly height: { px: number } }) {
  const view = useRef<HTMLDivElement | null>(null);
  const content = useRef<HTMLDivElement>(null);
  const { away, scrollToEnd } = useStickToBottom(view, content);
  return (
    <>
      <div
        data-testid="log"
        ref={(el) => {
          view.current = el;
          if (el !== null) {
            fakeScroller(el, height);
          }
        }}
      >
        <div ref={content} />
      </div>
      {away ? (
        <button onClick={() => scrollToEnd()} type="button">
          Latest
        </button>
      ) : null}
    </>
  );
}

function setup() {
  const height = { px: 2000 };
  render(<Log height={height} />);
  const log = screen.getByTestId("log");
  const grow = (px: number) => {
    height.px += px;
    act(() => {
      for (const callback of resized) {
        callback();
      }
    });
  };
  const scrollTo = (top: number) => {
    log.scrollTop = top;
    fireEvent.scroll(log);
  };
  return { grow, log, scrollTo };
}

describe("useStickToBottom", () => {
  it("opens at the end and stays there as the content grows", () => {
    const { grow, log } = setup();
    expect(log.scrollTop).toBe(1600);
    grow(250);
    expect(log.scrollTop).toBe(1850);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
  });

  it("stops following once the user scrolls up, and shows the way back", () => {
    const { grow, log, scrollTo } = setup();
    scrollTo(1200);
    grow(300);
    expect(log.scrollTop).toBe(1200);
    expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
  });

  it("keeps following through a nudge of a few px", () => {
    const { grow, log, scrollTo } = setup();
    scrollTo(1596);
    grow(100);
    expect(log.scrollTop).toBe(1700);
  });

  it("goes back to the end and follows again from the button", () => {
    const { grow, log, scrollTo } = setup();
    scrollTo(500);
    fireEvent.click(screen.getByRole("button", { name: "Latest" }));
    expect(log.scrollTop).toBe(1600);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    grow(80);
    expect(log.scrollTop).toBe(1680);
  });

  it("follows again once the user scrolls back down to the end", () => {
    const { grow, log, scrollTo } = setup();
    scrollTo(500);
    scrollTo(1600);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    grow(40);
    expect(log.scrollTop).toBe(1640);
  });

  it("keeps following when rows collapse and the view is clamped to the new end", () => {
    const { grow, log } = setup();
    grow(-500);
    fireEvent.scroll(log);
    grow(60);
    expect(log.scrollTop).toBe(1160);
  });

  it("keeps following when the view gets shorter and the browser nudges it up", () => {
    const { grow, log, scrollTo } = setup();
    // A band opens under the view: it is 150 px shorter, and the browser leaves it a pixel above where it was.
    view.px = 250;
    scrollTo(1599);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    grow(40);
    expect(log.scrollTop).toBe(1790);
  });
});
