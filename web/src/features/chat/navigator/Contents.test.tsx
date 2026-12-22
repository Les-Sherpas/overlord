import type { TranscriptEntry } from "@overlord/api/events";
import type { NavLine } from "@overlord/core/chat/navigator/entries";
import { currentIndex } from "@overlord/core/chat/navigator/layout";
import { longEntries, outlineOfEntries, sampleEntries } from "@overlord/core/chat/navigator/sample";
import { titleId } from "@overlord/core/chat/navigator/useTitles";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { PAGE_MARGIN } from "@/components/organisms/PageHeader";
import { Contents, LINE, lineTitle, WINDOW_FROM } from "./Contents";
import { MINIMAP_MAX, MINIMAP_MIN } from "./Minimap";
import {
  CONTENTS_GUTTER,
  columnLeft,
  columnWidth,
  fitOf,
  ICONS_GUTTER,
  ICONS_WIDTH,
  MINIMAP_GUTTER,
  NAV_EDGE,
  NAV_GAP,
} from "./Navigator";

const outline = outlineOfEntries(sampleEntries());

describe("the contents", () => {
  it("jumps to the row of the line pressed", async () => {
    const jump = vi.fn();
    render(<Contents current={0} jump={jump} lines={outline.lines} titles={new Map()} />);
    await userEvent.click(
      screen.getByRole("button", { name: /Your question: Is the minimap done/u }),
    );
    const line = outline.lines.find((l) => l.title === "Is the minimap done?");
    expect(jump).toHaveBeenCalledWith(line?.key);
  });

  it("names the kind of each line to a screen reader and marks the section the reader is in", () => {
    render(<Contents current={2} jump={vi.fn()} lines={outline.lines} titles={new Map()} />);
    expect(
      screen.getByRole("button", { name: "The agent asks: titles by heuristics or by a model?" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { current: "location" }).textContent).toBe("A model");
  });

  it("shows a model's title once it is kept, and the cut of the message's words until then", () => {
    const ask = outline.lines.find((l) => l.kind === "ask");
    if (ask?.ref === null || ask === undefined) {
      throw new Error("the sample has an ask with a key");
    }
    const titles = new Map([[titleId(ask.ref), "Heuristics or model for titles?"]]);
    expect(lineTitle(ask, titles)).toBe("Heuristics or model for titles?");
    expect(lineTitle(ask, new Map())).toBe(ask.title);
  });

  it("draws only the lines in view of a long conversation", () => {
    const long = outlineOfEntries(longEntries(400));
    expect(long.lines.length).toBeGreaterThan(WINDOW_FROM);
    const { container } = render(
      <Contents current={0} jump={vi.fn()} lines={long.lines} titles={new Map()} />,
    );
    expect(container.querySelectorAll("li").length).toBeLessThan(40);
    // The list still has the whole height, so its scrollbar is the conversation's.
    expect(container.querySelector("ul")?.style.height).toBe(`${long.lines.length * LINE}px`);
  });

  it("moves the focus to the last line of a long conversation on End, and back on Home", async () => {
    // jsdom lays nothing out: the list gets a height and keeps the scroll it is given.
    const scrolls = new WeakMap<Element, number>();
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(20 * LINE);
    vi.spyOn(Element.prototype, "scrollTop", "get").mockImplementation(function (this: Element) {
      return scrolls.get(this) ?? 0;
    });
    vi.spyOn(Element.prototype, "scrollTop", "set").mockImplementation(function (
      this: Element,
      top: number,
    ) {
      scrolls.set(this, top);
    });
    try {
      const long = outlineOfEntries(longEntries(400));
      render(<Contents current={0} jump={vi.fn()} lines={long.lines} titles={new Map()} />);
      screen.getAllByRole("button")[0]?.focus();
      await userEvent.keyboard("{End}");
      expect((document.activeElement as HTMLElement | null)?.dataset.line).toBe(
        String(long.lines.length - 1),
      );
      await userEvent.keyboard("{Home}");
      expect((document.activeElement as HTMLElement | null)?.dataset.line).toBe("0");
    } finally {
      vi.restoreAllMocks();
    }
  });

  it("keeps the line the reader is at in the Tab order of a long conversation, scrolled away from it", async () => {
    const long = outlineOfEntries(longEntries(400));
    const here = long.sections[300];
    render(
      <>
        <button type="button">before</button>
        <Contents current={300} jump={vi.fn()} lines={long.lines} titles={new Map()} />
        <button type="button">after</button>
      </>,
    );
    // The reader wheels the list back to its top: the line they are at leaves the drawn window.
    const scroller = screen.getByRole("list").parentElement;
    if (scroller === null) {
      throw new Error("the list scrolls in its own box");
    }
    scroller.scrollTop = 0;
    fireEvent.scroll(scroller);
    screen.getByRole("button", { name: "before" }).focus();
    await userEvent.tab();
    expect(document.activeElement?.getAttribute("aria-current")).toBe("location");
    expect(document.activeElement?.textContent).toBe(here?.title);
  });

  it("moves the focus a line on the arrows, stopping at both ends, and leaves other keys alone", async () => {
    render(<Contents current={0} jump={vi.fn()} lines={outline.lines} titles={new Map()} />);
    const buttons = screen.getAllByRole("button");
    buttons[0]?.focus();
    await userEvent.keyboard("{ArrowUp}");
    expect(document.activeElement).toBe(buttons[0]);
    await userEvent.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(buttons[1]);
    const other = fireEvent.keyDown(buttons[1] as HTMLElement, { key: "a" });
    expect(other).toBe(true);
    await userEvent.keyboard("{End}{ArrowDown}");
    expect(document.activeElement).toBe(buttons.at(-1));
  });

  it("takes no key from the list itself, only from a line", () => {
    const { container } = render(
      <Contents current={0} jump={vi.fn()} lines={outline.lines} titles={new Map()} />,
    );
    const list = container.querySelector("ul");
    if (list === null) {
      throw new Error("the contents have a list");
    }
    expect(fireEvent.keyDown(list, { key: "ArrowDown" })).toBe(true);
  });

  it("returns the Tab stop to the reader's section once the focus leaves the list", async () => {
    render(
      <>
        <Contents current={2} jump={vi.fn()} lines={outline.lines} titles={new Map()} />
        <button type="button">outside</button>
      </>,
    );
    const buttons = screen.getAllByRole("button");
    buttons[0]?.focus();
    await userEvent.keyboard("{ArrowDown}");
    expect(buttons[1]?.getAttribute("tabindex")).toBe("0");
    screen.getByRole("button", { name: "outside" }).focus();
    await waitFor(() =>
      expect(screen.getByRole("button", { current: "location" }).getAttribute("tabindex")).toBe(
        "0",
      ),
    );
    expect(buttons[1]?.getAttribute("tabindex")).toBe("-1");
  });

  it("draws the lines a taller list shows once it grows", () => {
    let grown: () => void = () => undefined;
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(changed: () => void) {
          grown = changed;
        }
        observe() {}
        disconnect() {}
      },
    );
    const height = vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(5 * LINE);
    try {
      const long = outlineOfEntries(longEntries(400));
      const { container } = render(
        <Contents current={0} jump={vi.fn()} lines={long.lines} titles={new Map()} />,
      );
      const before = container.querySelectorAll("li").length;
      height.mockReturnValue(40 * LINE);
      act(() => grown());
      expect(container.querySelectorAll("li").length).toBe(before + 35);
    } finally {
      vi.restoreAllMocks();
    }
  });
});

describe("the compact contents", () => {
  it("draws an icon a line with the title as its name, still jumping and marking the section", async () => {
    const jump = vi.fn();
    render(<Contents compact current={2} jump={jump} lines={outline.lines} titles={new Map()} />);
    const ask = screen.getByRole("button", {
      name: "The agent asks: titles by heuristics or by a model?",
    });
    // The name carries the title, and a label beside the icon on hover; nothing else is drawn, so the column stays narrow.
    expect(ask.textContent).toBe("");
    await userEvent.hover(ask);
    expect(
      await screen.findByText("The agent asks: titles by heuristics or by a model?"),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { current: "location" }).getAttribute("aria-label"),
    ).toContain("A model");
    await userEvent.click(ask);
    expect(jump).toHaveBeenCalledWith(outline.lines.find((l) => l.kind === "ask")?.key);
  });
});

describe("the contents' spine", () => {
  it("only draws the visible joins in one long section, including both window edges", () => {
    const lines: NavLine[] = Array.from({ length: 1_000 }, (_, i) => ({
      key: `line-${i}`,
      kind: i === 0 ? "user" : "done",
      level: i === 0 ? 0 : 1,
      ref: null,
      section: 0,
      title: `Line ${i}`,
    }));
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(10 * LINE);
    const { container } = render(
      <Contents current={0} jump={vi.fn()} lines={lines} titles={new Map()} />,
    );
    const list = screen.getByRole("list");
    const scroller = list.parentElement;
    if (scroller === null) {
      throw new Error("the list scrolls in its own box");
    }
    scroller.scrollTop = 500 * LINE;
    fireEvent.scroll(scroller);

    const joins = container.querySelectorAll<HTMLElement>('[data-span="spine"] > span');
    const visibleRows = list.querySelectorAll<HTMLLIElement>("li");
    expect(visibleRows.length).toBeLessThan(40);
    expect(joins.length).toBe(visibleRows.length); // One extra pinned row, balanced by the boundary join.
    expect(Number.parseFloat(joins[0]?.style.top ?? "")).toBe(487 * LINE + 24);
    expect(Number.parseFloat(joins[joins.length - 1]?.style.top ?? "")).toBe(521 * LINE + 24);
  });

  // A main session's chat: overlordd's notices over IRC before the user's first message, then more between their turns.
  const irc = (at: number, text: string): TranscriptEntry => ({
    at,
    from: "overlord",
    id: `irc${at}`,
    key: `irc:${at}`,
    role: "irc",
    text,
    ts: null,
  });
  const main = outlineOfEntries([
    irc(1, "[merge] called slot #901"),
    ...sampleEntries(),
    irc(2, "[chat-toc-broken] supervisor nudge: idle"),
  ]);

  it("draws the Start the IRC notices open with a glyph of its own, never a bare dot", () => {
    const { container } = render(
      <Contents compact current={0} jump={vi.fn()} lines={main.lines} titles={new Map()} />,
    );
    expect(main.lines[0]?.title).toBe("Start");
    expect(main.lines.filter((l) => l.key.startsWith("irc:"))).toHaveLength(1);
    expect(container.querySelector("svg.lucide-dot")).toBeNull();
    expect(container.querySelectorAll("button svg")).toHaveLength(main.lines.length);
  });

  it("sets a section's node and a moment's on one axis, icons alone or with their titles", () => {
    for (const compact of [true, false]) {
      const { unmount } = render(
        <Contents
          compact={compact}
          current={1}
          jump={vi.fn()}
          lines={main.lines}
          titles={new Map()}
        />,
      );
      const rows = screen.getAllByRole("button");
      // One left padding for every row: no moment is pushed right of its section.
      expect(new Set(rows.map((r) => r.dataset.node))).toEqual(new Set(["section", "moment"]));
      expect(new Set(rows.map((r) => r.className.match(/\bpl-\S+/u)?.[0]))).toEqual(
        new Set(["pl-3"]),
      );
      unmount();
    }
  });

  it("draws each title beside its node when there is room, and none in the icon column", () => {
    const { unmount } = render(
      <Contents current={0} jump={vi.fn()} lines={main.lines} titles={new Map()} />,
    );
    expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(
      main.lines.map((l) => l.title),
    );
    unmount();
    render(<Contents compact current={0} jump={vi.fn()} lines={main.lines} titles={new Map()} />);
    expect(screen.getAllByRole("button").every((b) => b.textContent === "")).toBe(true);
  });

  it("tints the reader's whole section, its moments included, and joins them by a spine", () => {
    const { container } = render(
      <Contents compact current={1} jump={vi.fn()} lines={main.lines} titles={new Map()} />,
    );
    const first = main.lines.findIndex((l) => l.level === 0 && l.section === 1);
    const count = main.lines.filter((l) => l.section === 1).length;
    expect(count).toBeGreaterThan(1);
    const tint = container.querySelector<HTMLElement>('[data-span="current"]');
    expect(tint?.style.top).toBe(`${first * LINE}px`);
    expect(tint?.style.height).toBe(`${count * LINE}px`);
    const spines = container.querySelectorAll('[data-span="spine"]');
    // A spine for each section with moments, none for one without.
    const withMoments = new Set(main.lines.filter((l) => l.level === 1).map((l) => l.section));
    expect(spines).toHaveLength(withMoments.size);
  });
});

describe("where the reader is", () => {
  it("is the last section that starts above the view's top, the first above them all", () => {
    const tops = [0, 400, 900, 2000];
    expect(currentIndex(tops, 0)).toBe(0);
    expect(currentIndex(tops, 380)).toBe(1);
    expect(currentIndex(tops, 899)).toBe(2);
    expect(currentIndex(tops, 5000)).toBe(3);
    expect(currentIndex([], 10)).toBe(0);
  });

  it("draws the contents in any gutter the icon column fits, their titles back once a column of them fits", () => {
    // A 1512 px window with the Brief open leaves a 148 px gutter: the spine of icons there, never the sheet's button.
    expect(fitOf("contents", 148)).toBe("icons");
    expect(columnWidth("contents", 148)).toBe(ICONS_WIDTH);
    expect(fitOf("contents", ICONS_GUTTER)).toBe("icons");
    expect(fitOf("contents", CONTENTS_GUTTER)).toBe("column");
    // The titles take all the gutter, less a margin each side, however wide.
    expect(columnWidth("contents", 600)).toBe(576);
    expect(fitOf("contents", ICONS_GUTTER - 1)).toBe("sheet");
  });

  it("draws the minimap from its narrowest gutter up, wider as the gutter widens, up to its widest", () => {
    expect(MINIMAP_GUTTER).toBe(40);
    expect(fitOf("minimap", MINIMAP_GUTTER - 1)).toBe("sheet");
    expect(fitOf("minimap", MINIMAP_GUTTER)).toBe("column");
    expect(columnWidth("minimap", MINIMAP_GUTTER)).toBe(MINIMAP_MIN);
    expect(columnWidth("minimap", 50)).toBe(34);
    expect(columnWidth("minimap", MINIMAP_MAX + PAGE_MARGIN - 1)).toBe(MINIMAP_MAX - 1);
    expect(columnWidth("minimap", MINIMAP_MAX + PAGE_MARGIN)).toBe(MINIMAP_MAX);
    // The gutter a 900 px pane leaves (193 px at the default measure) holds the map at its widest.
    expect(columnWidth("minimap", 193)).toBe(MINIMAP_MAX);
    expect(columnWidth("minimap", 500)).toBe(MINIMAP_MAX);
  });

  it("keeps the minimap at the log's edge, the page's margin from the text until its widest, never over it", () => {
    for (let gutter = MINIMAP_GUTTER; gutter <= 600; gutter++) {
      const width = columnWidth("minimap", gutter);
      expect(columnLeft("minimap", width, gutter)).toBe(0);
      const room = gutter - width;
      expect(room).toBe(width < MINIMAP_MAX ? PAGE_MARGIN : gutter - MINIMAP_MAX);
      expect(room).toBeGreaterThanOrEqual(PAGE_MARGIN);
    }
  });

  it("keeps the contents the same gap from the reading column, never over it nor past the panel's edge", () => {
    for (let gutter = 0; gutter <= 600; gutter++) {
      if (fitOf("contents", gutter) === "sheet") {
        continue;
      }
      const width = columnWidth("contents", gutter);
      const left = columnLeft("contents", width, gutter);
      expect(left + width + NAV_GAP).toBe(gutter);
      expect(left).toBeGreaterThanOrEqual(NAV_EDGE);
    }
  });
});
