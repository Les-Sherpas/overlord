import { describe, expect, it } from "vitest";
import { trackVisualViewport } from "./visualViewport";

/** A visual viewport a test moves: its height, offset and zoom, and the resize and scroll it fires. */
class FakeView extends EventTarget {
  height = 844;
  offsetTop = 0;
  scale = 1;
  move(change: Partial<Pick<FakeView, "height" | "offsetTop" | "scale">>, event: string): void {
    Object.assign(this, change);
    this.dispatchEvent(new Event(event));
  }
}

function tracked() {
  const root = document.createElement("html");
  const view = new FakeView();
  const stop = trackVisualViewport(root, view as unknown as VisualViewport, { innerHeight: 844 });
  const css = (name: string) => root.style.getPropertyValue(name);
  return { css, root, stop, view };
}

describe("trackVisualViewport", () => {
  it("fits the page to what iOS leaves above its keyboard, panned or not, and says a keyboard is up", () => {
    const { css, root, view } = tracked();
    expect([css("--viewport-height"), css("--viewport-top")]).toEqual(["844px", "0px"]);
    expect(root.hasAttribute("data-keyboard")).toBe(false);
    view.move({ height: 508 }, "resize");
    expect(css("--viewport-height")).toBe("508px");
    expect(root.hasAttribute("data-keyboard")).toBe(true);
    // iOS pans the page to bring the caret into view: the shell follows the visible part.
    view.move({ offsetTop: 120 }, "scroll");
    expect(css("--viewport-top")).toBe("120px");
    view.move({ height: 844, offsetTop: 0 }, "resize");
    expect([css("--viewport-height"), css("--viewport-top")]).toEqual(["844px", "0px"]);
    expect(root.hasAttribute("data-keyboard")).toBe(false);
  });

  it("takes a browser bar showing for no keyboard", () => {
    const { root, view } = tracked();
    view.move({ height: 790 }, "resize");
    expect(root.hasAttribute("data-keyboard")).toBe(false);
  });

  it.each([
    [119, false],
    [120, true],
    [121, true],
  ])("sets the keyboard flag after losing %i px of visible height: %s", (lost, keyboard) => {
    const { root, view } = tracked();
    view.move({ height: view.height - lost }, "resize");
    expect(root.hasAttribute("data-keyboard")).toBe(keyboard);
  });

  it("never shrinks the page on a pinch-zoom, and stops following once stopped", () => {
    const { css, stop, view } = tracked();
    view.move({ height: 400, offsetTop: 200, scale: 2 }, "resize");
    expect([css("--viewport-height"), css("--viewport-top")]).toEqual(["844px", "0px"]);
    stop();
    view.move({ height: 500, scale: 1 }, "resize");
    expect(css("--viewport-height")).toBe("844px");
  });
});
