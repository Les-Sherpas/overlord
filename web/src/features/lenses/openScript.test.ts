// @vitest-environment jsdom
import { LENS_ESCAPE, LENS_OPEN, OPEN_SCRIPT } from "@overlord/core/lenses/frame";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

/** The frame's open-on-click script run in jsdom, `parent` being this window: what it posts is what the host hears. */
describe("a click in a lens frame", () => {
  let posted: ReturnType<typeof vi.spyOn>;
  beforeAll(() => {
    new Function(OPEN_SCRIPT)();
  });
  beforeEach(() => {
    vi.useFakeTimers();
    posted = vi.spyOn(window.parent, "postMessage").mockImplementation(() => undefined);
  });
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = "";
    window.getSelection()?.removeAllRanges();
  });

  const click = (el: Element, moveBy = 0, detail = 1) => {
    const at = { button: 0, bubbles: true, cancelable: true, clientX: 10, clientY: 10 };
    el.dispatchEvent(Object.assign(new MouseEvent("pointerdown", at), { isPrimary: true }));
    el.dispatchEvent(new MouseEvent("click", { ...at, clientX: 10 + moveBy, detail }));
  };
  const settle = () => vi.advanceTimersByTime(400);
  const lens = (html: string) => {
    document.body.innerHTML = html;
    return document.body;
  };

  it("on plain text posts the request to open", () => {
    click(lens("<p id=a>words</p>").querySelector("#a") as Element);
    expect(posted).not.toHaveBeenCalled();
    settle();
    expect(posted).toHaveBeenCalledWith({ kind: LENS_OPEN }, "*");
  });

  it.each([
    "<a href='#x' id=a>link</a>",
    "<button id=a>go</button>",
    "<button><span id=a>in a button</span></button>",
    "<input id=a>",
    "<label id=a>name</label>",
    "<div id=a role=button>div button</div>",
    "<div id=a onclick='1'>handler</div>",
    "<div id=a style='cursor:pointer'>clickable</div>",
  ])("on %s opens nothing", (html) => {
    click(lens(html).querySelector("#a") as Element);
    settle();
    expect(posted).not.toHaveBeenCalled();
  });

  it("opens nothing when the lens cancels the click, the pointer dragged, or words are selected", () => {
    const body = lens("<p id=a>words</p>");
    const el = body.querySelector("#a") as Element;
    el.addEventListener("click", (e) => e.preventDefault());
    click(el);
    settle();
    click(lens("<p id=a>words</p>").querySelector("#a") as Element, 40);
    const p = lens("<p id=a>words</p>").querySelector("#a") as Element;
    window.getSelection()?.selectAllChildren(p);
    click(p);
    settle();
    expect(posted).not.toHaveBeenCalled();
  });

  it("opens nothing for a double click (a word selected)", () => {
    const p = lens("<p id=a>words</p>").querySelector("#a") as Element;
    click(p);
    click(p, 0, 2);
    settle();
    expect(posted).not.toHaveBeenCalled();
  });

  it("opens nothing for a click no press came before (Enter on a button)", () => {
    const p = lens("<p id=a>words</p>").querySelector("#a") as Element;
    p.dispatchEvent(new MouseEvent("click", { bubbles: true, button: 0 }));
    settle();
    expect(posted).not.toHaveBeenCalled();
  });

  it("posts an Esc the lens left alone", () => {
    document.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key: "Escape" }));
    expect(posted).toHaveBeenCalledWith({ kind: LENS_ESCAPE }, "*");
  });
});
