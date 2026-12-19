import { act, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { userScrolls, useStickToBottom } from "./useStickToBottom";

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

type Place = { readonly top: () => number | null; readonly keep: (top: number | null) => void };

function Log({ height, place }: { readonly height: { px: number }; readonly place?: Place }) {
  const view = useRef<HTMLDivElement | null>(null);
  const content = useRef<HTMLDivElement>(null);
  const { away, scrollToEnd } = useStickToBottom(view, content, place);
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
  /** The user scrolls the log to `top`, with the wheel. */
  const scrollTo = (top: number) => {
    fireEvent.wheel(log, { deltaY: top - log.scrollTop });
    log.scrollTop = top;
    fireEvent.scroll(log);
  };
  /** The browser or the page moves the log to `top`, with no input of the user's. */
  const moved = (top: number) => {
    log.scrollTop = top;
    fireEvent.scroll(log);
  };
  return { grow, height, log, moved, scrollTo };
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
    const { grow, log, moved } = setup();
    // A band opens under the view: it is 150 px shorter, and the browser leaves it a pixel above where it was.
    view.px = 250;
    moved(1599);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    grow(40);
    expect(log.scrollTop).toBe(1790);
  });

  it("keeps following when the browser moves the view up a pixel as the end runs on in the same frame", () => {
    // Seen in Chromium while a reply streams: pinned at 1600, the next scroll event reads 1599 over 28 px more content.
    const { height, log, moved } = setup();
    height.px += 28;
    moved(1599);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    expect(log.scrollTop).toBe(1628);
  });

  it("keeps following when the page moves the view far up, as a page of history landing above", () => {
    const { grow, height, log, moved } = setup();
    height.px += 3000;
    moved(3000);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    expect(log.scrollTop).toBe(4600);
    grow(50);
    expect(log.scrollTop).toBe(4650);
  });

  it("keeps following when a wheel turn down meets the browser's nudge up", () => {
    const { height, log, moved } = setup();
    fireEvent.wheel(log, { deltaY: 100 });
    height.px += 28;
    moved(1599);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
  });

  it("stops following on a key that scrolls up, and not on one typed into a field", () => {
    const { log, moved } = setup();
    const field = document.createElement("textarea");
    log.append(field);
    fireEvent.keyDown(field, { key: "PageUp" });
    moved(1200);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    fireEvent.keyDown(log, { key: "PageUp" });
    moved(800);
    expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
  });

  it("stops following when the user drags the scrollbar up, until they let go", () => {
    const { log, moved } = setup();
    fireEvent.pointerDown(log);
    moved(900);
    expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Latest" }));
    fireEvent.pointerUp(document);
    const later = performance.now() + 1_000;
    vi.spyOn(performance, "now").mockReturnValue(later);
    moved(1200);
    expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
  });

  it("stops following when a control outside the log scrolls it for the user", () => {
    const { log, moved } = setup();
    userScrolls(log);
    moved(300);
    expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
  });

  describe("the place the reader left", () => {
    /** Mounts a log over 2000 px whose place is kept in `held` across mounts, as a return to the chat does. */
    function mountKept(held: { top: number | null }) {
      return render(
        <Log
          height={{ px: 2000 }}
          place={{ keep: (top) => (held.top = top), top: () => held.top }}
        />,
      );
    }

    it("opens where the log it replaces left the reader, though it was drawn before that log kept its place", () => {
      // A route change: the new page's log renders while the old one is still up, and replaces it in one commit.
      const held: { top: number | null } = { top: null };
      const place: Place = { keep: (top) => (held.top = top), top: () => held.top };
      const view = render(<Log height={{ px: 2000 }} key="old" place={place} />);
      const log = screen.getByTestId("log");
      fireEvent.wheel(log, { deltaY: -1000 });
      log.scrollTop = 600;
      fireEvent.scroll(log);
      view.rerender(<Log height={{ px: 2000 }} key="new" place={place} />);
      expect(screen.getByTestId("log").scrollTop).toBe(600);
      expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
    });

    it("opens where the reader left it, off the end, with the way back showing", () => {
      const held: { top: number | null } = { top: null };
      const first = mountKept(held);
      const log = screen.getByTestId("log");
      fireEvent.wheel(log, { deltaY: -1000 });
      log.scrollTop = 600;
      fireEvent.scroll(log);
      first.unmount();
      expect(held.top).toBe(600);
      mountKept(held);
      expect(screen.getByTestId("log").scrollTop).toBe(600);
      expect(screen.getByRole("button", { name: "Latest" })).not.toBeNull();
    });

    it("opens on the end when the reader left it following the end", () => {
      const held: { top: number | null } = { top: null };
      mountKept(held).unmount();
      expect(held.top).toBeNull();
      mountKept(held);
      expect(screen.getByTestId("log").scrollTop).toBe(1600);
      expect(screen.queryByRole("button", { name: "Latest" })).toBeNull();
    });
  });
});
