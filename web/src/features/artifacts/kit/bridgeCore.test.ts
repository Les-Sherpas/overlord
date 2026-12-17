import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { install, selectorOf } from "./bridgeCore";

const RECT = { height: 8, width: 30, x: 10, y: 20 };
let parent: { postMessage: ReturnType<typeof vi.fn> };
let stop: () => void = () => undefined;

/** A message as the parent window posts it. */
function fromParent(data: unknown, source: unknown = parent): void {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: source });
  window.dispatchEvent(event);
}

beforeEach(() => {
  vi.stubGlobal("CSS", { escape: (s: string) => s.replace(/[^\w-]/gu, (c) => `\\${c}`) });
  window.history.replaceState(
    null,
    "",
    "/lavish/v/c/artifact/k/index.html?artifact_load_token=tok-1&overlord_scheme=dark",
  );
  parent = { postMessage: vi.fn() };
  Object.defineProperty(Range.prototype, "getBoundingClientRect", {
    configurable: true,
    value: () => ({ ...RECT, bottom: 28, left: 10, right: 40, top: 20 }),
  });
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(Range.prototype, "getBoundingClientRect");
  document.body.innerHTML = "";
});

describe("selectorOf", () => {
  beforeEach(() => {
    document.body.innerHTML =
      '<main><section id="plans"><div class="card">a</div><div class="card"><p>b</p></div></section>' +
      '<div id="twin">c</div><div id="twin">d</div></main>';
  });

  it("is an element's own id when it is unique", () => {
    expect(selectorOf(document.getElementById("plans") as Element)).toBe("#plans");
  });

  it("is the shortest path that matches its element alone, from the tag up, or from the nearest unique id", () => {
    expect(selectorOf(document.querySelector("p") as Element)).toBe("p");
    expect(selectorOf(document.querySelectorAll(".card")[1] as Element)).toBe(
      "#plans > div:nth-of-type(2)",
    );
  });

  it("walks up to the nearest unique id when the tags alone match others", () => {
    document.body.innerHTML =
      '<section id="plans"><div><span>a</span></div></section><section><div><span>b</span></div></section>';
    expect(selectorOf(document.querySelector("#plans span") as Element)).toBe(
      "#plans > div > span",
    );
  });

  it("ignores an id two elements share and walks to the root", () => {
    document.body.innerHTML =
      '<main><div id="twin"><i>c</i></div><div id="twin"><i>d</i></div></main>';
    expect(selectorOf(document.querySelectorAll("#twin")[1] as Element)).toBe("div:nth-of-type(2)");
    document.body.innerHTML =
      '<main><div id="twin"><i>c</i></div></main><aside><div id="twin"><i>d</i></div></aside>';
    expect(selectorOf(document.querySelector("aside i") as Element)).toBe("aside > div > i");
  });

  it("is html for the root", () => {
    expect(selectorOf(document.documentElement)).toBe("html");
  });

  it("is never cut and always matches its element alone, however deep and class-heavy the page is", () => {
    document.body.innerHTML = `${'<div class="p-4 flex items-center justify-between gap-4">'.repeat(12)}x${"</div>".repeat(12)}`;
    for (const el of document.querySelectorAll("div")) {
      const selector = selectorOf(el);
      expect([...document.querySelectorAll(selector)]).toEqual([el]);
    }
    const deepest = [...document.querySelectorAll("div")].at(-1) as Element;
    expect(selectorOf(deepest).split(" > ").length).toBeGreaterThan(8);
  });

  it("stays short on a deep page when its element is unique by its tag", () => {
    document.body.innerHTML = `<aside>${"<section>".repeat(9)}<em>x</em>${"</section>".repeat(9)}</aside><div>y</div>`;
    const em = document.querySelector("em") as Element;
    expect(selectorOf(em)).toBe("em");
  });
});

describe("install", () => {
  it("sets the scheme its URL names, then follows the parent's scheme messages only", () => {
    stop = install(window, parent as unknown as Window);
    const root = document.documentElement;
    expect(root.getAttribute("data-overlord-scheme")).toBe("dark");
    fromParent({ scheme: "light", type: "overlord:scheme" });
    expect(root.getAttribute("data-overlord-scheme")).toBe("light");
    fromParent({ scheme: "dark", type: "overlord:scheme" }, window);
    expect(root.getAttribute("data-overlord-scheme")).toBe("light");
  });

  it("reports a selection on mouseup with its text, selector, tag, box and load token", () => {
    document.body.innerHTML = '<p id="x">  Hello   world </p>';
    stop = install(window, parent as unknown as Window);
    const range = document.createRange();
    range.selectNodeContents(document.getElementById("x") as Element);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
    expect(parent.postMessage).toHaveBeenCalledWith(
      {
        artifact_load_token: "tok-1",
        rect: RECT,
        selector: "#x",
        tag: "p",
        text: "Hello   world",
        type: "overlord:selection",
      },
      "*",
    );
  });

  it("reports nothing for an empty selection", () => {
    stop = install(window, parent as unknown as Window);
    document.getSelection()?.removeAllRanges();
    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
    expect(parent.postMessage).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "overlord:selection" }),
      "*",
    );
  });

  it("says it is ready as it starts, with its load token", () => {
    stop = install(window, parent as unknown as Window);
    expect(parent.postMessage).toHaveBeenCalledWith(
      { artifact_load_token: "tok-1", type: "overlord:ready" },
      "*",
    );
  });

  it("hands Escape and the dock's fold shortcut to the viewer, and no other key", () => {
    stop = install(window, parent as unknown as Window);
    const press = (init: KeyboardEventInit) =>
      document.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));
    press({ code: "KeyA", key: "a" });
    press({ code: "KeyB", key: "b" });
    press({ altKey: true, code: "KeyB", key: "b" });
    expect(parent.postMessage).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "overlord:key" }),
      "*",
    );
    press({ code: "Escape", key: "Escape" });
    press({ altKey: true, code: "KeyB", ctrlKey: true, key: "∫" });
    expect(parent.postMessage).toHaveBeenCalledWith(
      {
        altKey: false,
        artifact_load_token: "tok-1",
        code: "Escape",
        ctrlKey: false,
        key: "Escape",
        metaKey: false,
        shiftKey: false,
        type: "overlord:key",
      },
      "*",
    );
    expect(parent.postMessage).toHaveBeenCalledWith(
      expect.objectContaining({ code: "KeyB", ctrlKey: true, type: "overlord:key" }),
      "*",
    );
  });

  it("quotes an element's words without its script or style text", () => {
    document.body.innerHTML =
      '<section id="s"><style>.x{color:red}</style><p>Hello</p><script>var secret = 1;</script><p>world</p></section>';
    stop = install(window, parent as unknown as Window);
    fromParent({ on: true, type: "overlord:citeElement" });
    (document.getElementById("s") as Element).dispatchEvent(
      new MouseEvent("click", { bubbles: true, cancelable: true }),
    );
    expect(parent.postMessage).toHaveBeenCalledWith(
      expect.objectContaining({ text: "Hello world", type: "overlord:element" }),
      "*",
    );
  });

  it("reports a selection that holds still, with no mouse up (a long press, Shift+Arrows), once", () => {
    vi.useFakeTimers();
    try {
      document.body.innerHTML = '<p id="x">Hello world</p>';
      stop = install(window, parent as unknown as Window);
      const range = document.createRange();
      range.selectNodeContents(document.getElementById("x") as Element);
      document.getSelection()?.removeAllRanges();
      document.getSelection()?.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      expect(parent.postMessage).not.toHaveBeenCalledWith(
        expect.objectContaining({ type: "overlord:selection" }),
        "*",
      );
      vi.advanceTimersByTime(300);
      document.dispatchEvent(new Event("selectionchange"));
      vi.advanceTimersByTime(300);
      expect(
        parent.postMessage.mock.calls.filter(
          ([message]) => (message as { type: string }).type === "overlord:selection",
        ),
      ).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("holds its report while a button is down, so a drag reports on mouse up", () => {
    vi.useFakeTimers();
    try {
      document.body.innerHTML = '<p id="x">Hello world</p>';
      stop = install(window, parent as unknown as Window);
      document.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
      const range = document.createRange();
      range.selectNodeContents(document.getElementById("x") as Element);
      document.getSelection()?.removeAllRanges();
      document.getSelection()?.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      vi.advanceTimersByTime(1000);
      expect(parent.postMessage).not.toHaveBeenCalledWith(
        expect.objectContaining({ type: "overlord:selection" }),
        "*",
      );
      document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
      expect(parent.postMessage).toHaveBeenCalledWith(
        expect.objectContaining({ type: "overlord:selection" }),
        "*",
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("says when a reported selection collapses, and not otherwise nor while Cite element is on", () => {
    document.body.innerHTML = '<p id="x">Hello world</p>';
    stop = install(window, parent as unknown as Window);
    document.getSelection()?.removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
    expect(parent.postMessage).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "overlord:unselect" }),
      "*",
    );
    const range = document.createRange();
    range.selectNodeContents(document.getElementById("x") as Element);
    document.getSelection()?.addRange(range);
    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
    document.getSelection()?.removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
    expect(parent.postMessage).toHaveBeenCalledWith(
      { artifact_load_token: "tok-1", type: "overlord:unselect" },
      "*",
    );
    parent.postMessage.mockClear();
    fromParent({ on: true, type: "overlord:citeElement" });
    document.dispatchEvent(new Event("selectionchange"));
    expect(parent.postMessage).not.toHaveBeenCalled();
  });

  it("drops the page's selection when the viewer says so", () => {
    document.body.innerHTML = '<p id="x">Hello world</p>';
    stop = install(window, parent as unknown as Window);
    const range = document.createRange();
    range.selectNodeContents(document.getElementById("x") as Element);
    document.getSelection()?.addRange(range);
    fromParent({ type: "overlord:clearSelection" });
    expect(document.getSelection()?.isCollapsed).toBe(true);
  });

  it("with Cite element on, shows a crosshair over the page's own cursors; off, takes it away", () => {
    stop = install(window, parent as unknown as Window);
    fromParent({ on: true, type: "overlord:citeElement" });
    expect(document.head.textContent).toContain("cursor:crosshair");
    fromParent({ on: false, type: "overlord:citeElement" });
    expect(document.head.textContent).not.toContain("cursor:crosshair");
  });

  it("read-only, stops a press, click, typing and submit in a form or a field, not elsewhere; not read-only, lets them through", () => {
    document.body.innerHTML =
      '<form><input id="f"><button type="submit">Go</button></form><button id="tab" type="button">Tab</button>';
    stop = install(window, parent as unknown as Window);
    const types = ["pointerdown", "mousedown", "click", "dblclick", "beforeinput", "submit"];
    const prevented = (el: Element) =>
      types.map((type) => {
        const event = new Event(type, { bubbles: true, cancelable: true });
        el.dispatchEvent(event);
        return event.defaultPrevented;
      });
    const field = document.getElementById("f") as HTMLInputElement;
    const submit = document.querySelector("form button") as HTMLButtonElement;
    const tab = document.getElementById("tab") as HTMLButtonElement;
    const none = types.map(() => false);
    const all = types.map(() => true);
    expect(prevented(field)).toEqual(none);
    fromParent({ on: true, type: "overlord:readOnly" });
    expect(prevented(field)).toEqual(all);
    expect(prevented(submit)).toEqual(all);
    expect(prevented(document.querySelector("form") as HTMLFormElement)).toEqual(all);
    expect(prevented(tab)).toEqual(none);
    expect(document.head.textContent).toContain("cursor:not-allowed");
    fromParent({ on: false, type: "overlord:readOnly" });
    expect(prevented(field)).toEqual(none);
    expect(document.head.textContent).not.toContain("cursor:not-allowed");
  });

  it("with Cite element on, outlines an SVG element too", () => {
    document.body.innerHTML = '<svg><circle id="c" r="4"></circle></svg>';
    stop = install(window, parent as unknown as Window);
    fromParent({ on: true, type: "overlord:citeElement" });
    const circle = document.getElementById("c") as unknown as SVGElement;
    circle.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    expect(circle.style.outline).not.toBe("");
  });

  it("with Cite element on, stops a press, a middle click, a double click and a form submit; off, lets them through", () => {
    document.body.innerHTML = '<form><button type="submit">Go</button></form>';
    stop = install(window, parent as unknown as Window);
    const button = document.querySelector("button") as HTMLButtonElement;
    const types = ["pointerdown", "mousedown", "auxclick", "dblclick", "submit"];
    const defaultPrevented = () =>
      types.map((type) => {
        const event = new Event(type, { bubbles: true, cancelable: true });
        button.dispatchEvent(event);
        return event.defaultPrevented;
      });
    expect(defaultPrevented()).toEqual([false, false, false, false, false]);
    fromParent({ on: true, type: "overlord:citeElement" });
    expect(defaultPrevented()).toEqual([true, true, true, true, true]);
  });

  it("with Cite element on, outlines the hovered element and reports a click instead of doing it", () => {
    document.body.innerHTML = '<section id="s"><button type="button">Pick</button></section>';
    stop = install(window, parent as unknown as Window);
    const button = document.querySelector("button") as HTMLButtonElement;
    const clicked = vi.fn();
    button.addEventListener("click", clicked);
    fromParent({ on: true, type: "overlord:citeElement" });
    button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    expect(button.style.outline).not.toBe("");
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    button.dispatchEvent(click);
    expect(click.defaultPrevented).toBe(true);
    expect(clicked).not.toHaveBeenCalled();
    expect(parent.postMessage).toHaveBeenCalledWith(
      {
        artifact_load_token: "tok-1",
        rect: { height: 0, width: 0, x: 0, y: 0 },
        selector: "button",
        tag: "button",
        text: "Pick",
        type: "overlord:element",
      },
      "*",
    );
    fromParent({ on: false, type: "overlord:citeElement" });
    expect(button.style.outline).toBe("");
    button.click();
    expect(clicked).toHaveBeenCalledOnce();
  });
});
