import { type Citation, ComposerContext } from "@overlord/core/chat/cite";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CiteSelection } from "./CiteSelection";

/** The log's visible band, and where the next selection is drawn. */
const VIEW = new DOMRect(0, 0, 600, 400);
let selected = new DOMRect(100, 100, 80, 20);

/** jsdom lays nothing out: the selection's box is whatever the test says. */
beforeEach(() => {
  selected = new DOMRect(100, 100, 80, 20);
  Object.defineProperty(Range.prototype, "getBoundingClientRect", {
    configurable: true,
    value: () => selected,
  });
});

afterEach(() => {
  Reflect.deleteProperty(Range.prototype, "getBoundingClientRect");
  document.getSelection()?.removeAllRanges();
  cleanup();
});

function Chat({
  cite,
  onSpinoff,
}: {
  readonly cite: (c: Citation) => void;
  readonly onSpinoff?: ((c: Citation) => void) | undefined;
}) {
  const frame = useRef<HTMLDivElement>(null);
  const log = useRef<HTMLDivElement>(null);
  return (
    <ComposerContext value={{ cite }}>
      <div ref={frame}>
        <div data-testid="log" ref={log}>
          <div
            data-cite-at="1764223920000"
            data-cite-author="Lead"
            data-cite-key="assistant:1764223920000"
          >
            <blockquote data-testid="quote">Earlier: ship it on Friday</blockquote>
            <p data-cite-text="">First reply, with words to quote.</p>
          </div>
          <div data-cite-author="w1" data-cite-key="assistant:2">
            <p data-cite-text="">Second reply from the worker.</p>
          </div>
        </div>
        <p data-testid="outside">Not in the log at all.</p>
        <CiteSelection frame={frame} log={log} onSpinoff={onSpinoff} />
      </div>
    </ComposerContext>
  );
}

function setup(onSpinoff?: (c: Citation) => void) {
  const cite = vi.fn<(c: Citation) => void>();
  render(<Chat cite={cite} onSpinoff={onSpinoff} />);
  vi.spyOn(screen.getByTestId("log"), "getBoundingClientRect").mockReturnValue(VIEW);
  return { cite, user: userEvent.setup() };
}

/** Selects from `[from, fromAt]` to `[to, toAt]` and tells the page, as the browser does. */
function select(from: Node, fromAt: number, to: Node, toAt: number) {
  act(() => {
    document.getSelection()?.setBaseAndExtent(from, fromAt, to, toAt);
    document.dispatchEvent(new Event("selectionchange"));
  });
}

/** The first text node of the element with `text`. */
function textOf(text: string): Text {
  const node = screen.getByText(text).firstChild;
  if (!(node instanceof Text)) {
    throw new Error(`no text in ${text}`);
  }
  return node;
}

const FIRST = "First reply, with words to quote.";
const SECOND = "Second reply from the worker.";
const cite = () => screen.queryByRole("button", { name: "Cite" });

describe("CiteSelection", () => {
  it("offers Cite under words selected in one message", () => {
    setup();
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    expect(cite()).not.toBeNull();
  });

  it("offers nothing for a selection across two messages", () => {
    setup();
    select(textOf(FIRST), 0, textOf(SECOND), 6);
    expect(cite()).toBeNull();
  });

  it("offers nothing inside a quote a message carries", () => {
    setup();
    const quote = textOf("Earlier: ship it on Friday");
    select(quote, 0, quote, 7);
    expect(cite()).toBeNull();
  });

  it("offers nothing outside the log", () => {
    setup();
    const outside = textOf("Not in the log at all.");
    select(outside, 0, outside, 3);
    expect(cite()).toBeNull();
  });

  it("offers nothing for a selection of blanks", () => {
    setup();
    const first = textOf(FIRST);
    select(first, 5, first, 6);
    expect(cite()).toBeNull();
  });

  it("offers nothing for a selection scrolled out of view", () => {
    setup();
    selected = new DOMRect(100, 500, 80, 20);
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    expect(cite()).toBeNull();
  });

  it("cites the excerpt with its message's author, key and time at once, and clears the selection", async () => {
    const { cite: cited, user } = setup();
    select(textOf(FIRST), 0, textOf(FIRST), 11);
    await user.click(screen.getByRole("button", { name: "Cite" }));
    expect(cited).toHaveBeenCalledExactlyOnceWith({
      excerpt: "First reply",
      source: { at: 1764223920000, author: "Lead", key: "assistant:1764223920000" },
    });
    expect(cite()).toBeNull();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(document.getSelection()?.isCollapsed).toBe(true);
  });

  it("cites a message with no time citing none, and a second selection cites again", async () => {
    const { cite: cited, user } = setup();
    select(textOf(SECOND), 0, textOf(SECOND), 6);
    await user.click(screen.getByRole("button", { name: "Cite" }));
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    await user.click(screen.getByRole("button", { name: "Cite" }));
    expect(cited).toHaveBeenCalledTimes(2);
    expect(cited).toHaveBeenNthCalledWith(1, {
      excerpt: "Second",
      source: { at: null, author: "w1", key: "assistant:2" },
    });
  });

  it("stands the button in one row of actions", () => {
    setup();
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    expect(cite()?.closest('[data-slot="cite-actions"]')).not.toBeNull();
  });

  it("follows the selection as the log scrolls, and goes when it is out of view", () => {
    setup();
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    selected = new DOMRect(100, -100, 80, 20);
    act(() => {
      screen.getByTestId("log").dispatchEvent(new Event("scroll"));
    });
    expect(cite()).toBeNull();
  });

  it("opens a spin-off on the selection without citing it, on a desktop width", async () => {
    const onSpinoff = vi.fn<(c: Citation) => void>();
    const { cite: cited, user } = setup(onSpinoff);
    select(textOf(FIRST), 0, textOf(FIRST), 11);
    await user.click(screen.getByRole("button", { name: "Spin-off" }));
    expect(onSpinoff).toHaveBeenCalledExactlyOnceWith({
      excerpt: "First reply",
      source: { at: 1764223920000, author: "Lead", key: "assistant:1764223920000" },
    });
    expect(cited).not.toHaveBeenCalled();
    expect(cite()).toBeNull();
  });

  it("offers no Spin-off below the phone breakpoint", () => {
    const narrow = vi
      .spyOn(globalThis, "matchMedia")
      .mockImplementation(
        (query) =>
          Object.assign(new EventTarget(), { matches: true, media: query }) as MediaQueryList,
      );
    setup(vi.fn());
    select(textOf(FIRST), 0, textOf(FIRST), 5);
    expect(cite()).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Spin-off" })).toBeNull();
    narrow.mockRestore();
  });
});
