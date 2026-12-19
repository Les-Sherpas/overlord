import {
  LENS_ANNOTATE,
  LENS_ELEMENT,
  LENS_HEIGHT,
  LENS_IMAGE,
  LENS_READY,
  LENS_WHEEL,
} from "@overlord/core/lenses/frame";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { lensDocumentOf } from "@/test/lensFrame";
import { LensBody, type LensHost } from "./LensBody";

/** The frame reports `height` to its host as its own window would. */
function report(frame: HTMLIFrameElement, height: number) {
  act(() => {
    window.dispatchEvent(
      new MessageEvent("message", {
        data: { height, kind: LENS_HEIGHT },
        source: frame.contentWindow,
      }),
    );
  });
}

function mount(host: LensHost) {
  const view = render(<LensBody host={host} html="<p>hi</p>" title="Report" />);
  return view.container.querySelector("iframe") as HTMLIFrameElement;
}

describe("a lens frame's height", () => {
  it.each([
    ["chat", 60],
    ["dashboard", 1800],
    ["pin", 90],
    ["reader", 5000],
  ] as const)(
    "follows its content in the %s, with no cap of its own on the frame (%ipx)",
    (host, height) => {
      const frame = mount(host);
      report(frame, height);
      expect(frame.style.height).toBe(`${height}px`);
      expect(frame.className).not.toMatch(/max-h/u);
      report(frame, 40);
      expect(frame.style.height).toBe("40px");
    },
  );

  it("does not draw a tiny fixed strip before the first report that a later report then jumps from", () => {
    const frame = mount("reader");
    expect(Number.parseInt(frame.style.height, 10)).toBeGreaterThanOrEqual(96);
  });

  it("ignores a report from another window", () => {
    const frame = mount("reader");
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", { data: { height: 777, kind: LENS_HEIGHT }, source: window }),
      );
    });
    expect(frame.style.height).not.toBe("777px");
  });

  it("stops following a frame that grows on every resize, keeping the height it had", () => {
    const frame = mount("reader");
    for (let at = 1; at <= 100; at += 1) {
      report(frame, 100 + at);
    }
    const kept = Number.parseInt(frame.style.height, 10);
    expect(kept).toBeLessThan(200);
    report(frame, 9000);
    expect(frame.style.height).toBe(`${kept}px`);
  });
});

describe("a lens frame's document", () => {
  it("loads the shell, not a srcdoc that would inherit the page's CSP, and hands it the lens once ready", () => {
    const view = render(<LensBody host="chat" html="<p>first</p>" title="Report" />);
    const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
    expect(frame.hasAttribute("srcdoc")).toBe(false);
    const handed = lensDocumentOf(frame);
    expect(handed).toContain("<p>first</p>");
    // The frame's own script (its height report) runs only because the shell's CSP admits inline scripts.
    expect(handed).toContain("overlord-card-height");
  });

  it("loads a fresh shell for new HTML and grows to the new content's height", () => {
    const view = render(<LensBody host="chat" html="<p>first</p>" title="Report" />);
    const first = view.container.querySelector("iframe") as HTMLIFrameElement;
    report(first, 60);
    view.rerender(<LensBody host="chat" html="<p>second</p>" title="Report" />);
    const second = view.container.querySelector("iframe") as HTMLIFrameElement;
    expect(second).not.toBe(first);
    expect(lensDocumentOf(second)).toContain("<p>second</p>");
    report(second, 480);
    expect(second.style.height).toBe("480px");
  });
});

describe("a long lens", () => {
  it("is folded in the chat past its generous height, whole again on Show all", async () => {
    const frame = mount("chat");
    report(frame, 400);
    expect(screen.queryByRole("button", { name: "Show all" })).toBeNull();
    report(frame, 3000);
    const more = screen.getByRole("button", { name: "Show all" });
    expect(frame.parentElement?.hasAttribute("data-lens-folded")).toBe(true);
    act(() => more.click());
    expect(frame.parentElement?.hasAttribute("data-lens-folded")).toBe(false);
    expect(screen.getByRole("button", { name: "Show less" })).toBeTruthy();
  });

  it.each(["reader", "dashboard"] as const)(
    "is never folded in the %s: the reader or the tile scrolls",
    (host) => {
      const frame = mount(host);
      report(frame, 6000);
      expect(screen.queryByRole("button", { name: "Show all" })).toBeNull();
      expect(frame.parentElement?.hasAttribute("data-lens-folded")).toBe(false);
    },
  );
});

describe("a picture in a lens", () => {
  it("opens in the image viewer when the frame posts it, and not when it is not a raster picture", async () => {
    const frame = mount("reader");
    const post = (src: string) =>
      act(() => {
        window.dispatchEvent(
          new MessageEvent("message", {
            data: { kind: LENS_IMAGE, name: "Graph", src },
            source: frame.contentWindow,
          }),
        );
      });
    post("data:image/svg+xml,<svg/>");
    expect(screen.queryByRole("dialog")).toBeNull();
    post("data:image/png;base64,iVBORw0KGgo=");
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });
});

describe("a chat lens away from the view", () => {
  /** The IntersectionObservers the frames made, and a way to say whether their box is near the view. */
  let seen: { callback: IntersectionObserverCallback; target: Element | null }[] = [];
  function nearView(near: boolean) {
    act(() => {
      for (const one of seen) {
        one.callback(
          [{ isIntersecting: near, target: one.target } as IntersectionObserverEntry],
          {} as IntersectionObserver,
        );
      }
    });
  }

  beforeEach(() => {
    seen = [];
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        readonly one: { callback: IntersectionObserverCallback; target: Element | null };
        constructor(callback: IntersectionObserverCallback) {
          this.one = { callback, target: null };
          seen.push(this.one);
        }
        observe(target: Element) {
          this.one.target = target;
        }
        disconnect() {}
      },
    );
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("drops its frame while away and keeps the room it took, then runs it again at that height", () => {
    const view = render(<LensBody host="chat" html="<p>table</p>" title="Report" />);
    nearView(true);
    report(view.container.querySelector("iframe") as HTMLIFrameElement, 640);
    nearView(false);
    expect(view.container.querySelector("iframe")).toBeNull();
    const room = view.container.querySelector<HTMLElement>("[data-lens-asleep]");
    expect(room?.style.height).toBe("640px");
    nearView(true);
    expect(view.container.querySelector("iframe")?.style.height).toBe("640px");
  });

  it("opens at the height it last reported when its row is drawn again, before the new frame reports", () => {
    const first = render(<LensBody host="chat" html="<p>table</p>" title="Report" />);
    nearView(true);
    report(first.container.querySelector("iframe") as HTMLIFrameElement, 640);
    first.unmount();
    const again = render(<LensBody host="chat" html="<p>table</p>" title="Report" />);
    expect(again.container.querySelector<HTMLElement>("[data-lens-asleep]")?.style.height).toBe(
      "640px",
    );
    nearView(true);
    expect(again.container.querySelector("iframe")?.style.height).toBe("640px");
  });
});

describe("a lens frame's annotation", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("turns the picker on in a frame drawn again while Annotate is on, as a chat lens back near the view is", async () => {
    const view = render(
      <LensBody annotate="/w-lens" host="chat" html="<p>hi</p>" lensId="deploys" title="Report" />,
    );
    await userEvent.click(screen.getByRole("button", { name: "Annotate" }));
    const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
    const posted = vi.spyOn(frame.contentWindow as Window, "postMessage");
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", { data: { kind: LENS_READY }, source: frame.contentWindow }),
      );
    });
    expect(posted).toHaveBeenCalledWith({ kind: LENS_ANNOTATE, on: true }, "*");
  });

  it("offers no Annotate and no picker while the flag is off", () => {
    const view = render(<LensBody host="chat" html="<p>hi</p>" lensId="deploys" title="Report" />);
    expect(screen.queryByRole("button", { name: "Annotate" })).toBeNull();
    const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
    expect(frame.getAttribute("data-lens-id")).toBe("deploys");
    expect(lensDocumentOf(frame)).not.toContain(LENS_ELEMENT);
  });

  it("posts the picked element's comment to the lens's agentation session through the proxy", async () => {
    const calls: { url: string; body: unknown }[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (url: string, init: RequestInit) => {
        calls.push({ body: JSON.parse(init.body as string), url });
        return Response.json({ id: "s-lens" });
      }),
    );
    const view = render(
      <LensBody annotate="/w-lens" host="chat" html="<p>hi</p>" lensId="deploys" title="Report" />,
    );
    const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
    expect(lensDocumentOf(frame)).toContain(LENS_ANNOTATE);
    const posted = vi.spyOn(frame.contentWindow as Window, "postMessage");
    await userEvent.click(screen.getByRole("button", { name: "Annotate" }));
    expect(posted).toHaveBeenCalledWith({ kind: LENS_ANNOTATE, on: true }, "*");
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          data: {
            kind: LENS_ELEMENT,
            rect: { height: 10, width: 50, x: 5, y: 6 },
            selector: "p",
            tag: "p",
            text: "hi",
          },
          source: frame.contentWindow,
        }),
      );
    });
    await userEvent.type(await screen.findByRole("textbox"), "wrong colour");
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() => expect(calls).toHaveLength(2));
    const endpoint = `${location.origin}/agentation/%2Fw-lens`;
    expect(calls[0]).toEqual({
      body: { url: "overlord://lens/deploys" },
      url: `${endpoint}/sessions`,
    });
    expect(calls[1]?.url).toBe(`${endpoint}/sessions/s-lens/annotations`);
    expect(calls[1]?.body).toMatchObject({
      comment: "wrong colour",
      elementPath: "p",
      url: "overlord://lens/deploys",
    });
  });
});

describe("a wheel turn over a lens frame", () => {
  /** A scrolling log of `extent` px in a 400px view, scrolled to `top`, around a lens frame. */
  function mountInLog(top: number, extent = 2000) {
    const view = render(
      <div role="log" style={{ overflowY: "auto" }}>
        <LensBody host="chat" html="<p>hi</p>" title="Report" />
      </div>,
    );
    const log = view.getByRole("log");
    Object.defineProperty(log, "clientHeight", { configurable: true, value: 400 });
    Object.defineProperty(log, "scrollHeight", { configurable: true, value: extent });
    log.scrollTop = top;
    const scrollBy = vi.fn();
    log.scrollBy = scrollBy;
    const frame = view.container.querySelector("iframe") as HTMLIFrameElement;
    // jsdom has no pointer: the frame is hovered unless a test says otherwise.
    vi.spyOn(frame, "matches").mockImplementation((selector: string) => selector === ":hover");
    return { frame, log, scrollBy };
  }

  function turn(frame: HTMLIFrameElement, deltaX: number, deltaY: number, deltaMode = 0) {
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          data: { deltaMode, deltaX, deltaY, kind: LENS_WHEEL },
          source: frame.contentWindow,
        }),
      );
    });
  }

  it("scrolls the log the frame sits in, and lets the log see the user's wheel first", () => {
    const { frame, log, scrollBy } = mountInLog(300);
    const seen = vi.fn();
    log.addEventListener("wheel", seen);
    turn(frame, 0, -120);
    expect(seen).toHaveBeenCalledOnce();
    expect(scrollBy).toHaveBeenCalledWith({ behavior: "instant", left: 0, top: -120 });
  });

  it("leaves a log that is at its edge in that direction alone, and ends in the window", () => {
    const window_ = vi.spyOn(window, "scrollBy").mockImplementation(() => undefined);
    const { frame, scrollBy } = mountInLog(0);
    turn(frame, 0, -120);
    expect(scrollBy).not.toHaveBeenCalled();
    expect(window_).toHaveBeenCalledWith({ behavior: "instant", left: 0, top: -120 });
    window_.mockRestore();
  });

  it("ignores a turn while the pointer is elsewhere: the lens's script cannot scroll the chat by itself", () => {
    const { frame, scrollBy } = mountInLog(300);
    vi.spyOn(frame, "matches").mockReturnValue(false);
    turn(frame, 0, -120);
    expect(scrollBy).not.toHaveBeenCalled();
  });

  it("moves at most one view of the log per turn, and a page-mode turn is one view of the log", () => {
    const { frame, scrollBy } = mountInLog(300);
    turn(frame, 0, 1e7);
    expect(scrollBy).toHaveBeenLastCalledWith({ behavior: "instant", left: 0, top: 400 });
    turn(frame, 0, 1, 2);
    expect(scrollBy).toHaveBeenLastCalledWith({ behavior: "instant", left: 0, top: 400 });
    turn(frame, 0, 3, 1);
    expect(scrollBy).toHaveBeenLastCalledWith({ behavior: "instant", left: 0, top: 48 });
  });

  it("ignores a turn from another window", () => {
    const { scrollBy } = mountInLog(300);
    act(() => {
      window.dispatchEvent(
        new MessageEvent("message", {
          data: { deltaMode: 0, deltaX: 0, deltaY: 120, kind: LENS_WHEEL },
          source: window,
        }),
      );
    });
    expect(scrollBy).not.toHaveBeenCalled();
  });
});
