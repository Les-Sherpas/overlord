import type { NavMark } from "@overlord/core/chat/navigator/entries";
import type { LogLayout } from "@overlord/core/chat/navigator/layout";
import { outlineOfEntries, sampleEntries } from "@overlord/core/chat/navigator/sample";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Pen } from "@/test/pen";
import { CURSOR_MIN, Minimap } from "./Minimap";

const outline = outlineOfEntries(sampleEntries());
const ROW = 100;
const HEIGHT = outline.marks.length * ROW;
/** The column is as high as the log is tall over 10: every log pixel is a tenth of a map pixel. */
const COLUMN = HEIGHT / 10;
const VIEW = 400;
const MAX = HEIGHT - VIEW;

const layout: LogLayout = {
  boxes: new Map(outline.marks.map((m, i) => [m.key, { height: ROW - 20, top: i * ROW }])),
  gutter: 100,
  height: HEIGHT,
  view: VIEW,
};
const titles = outline.sections.map((s) => `Section: ${s.title}`);

/** A log scrolled at `scrollTop` that remembers where it was sent. */
function logAt(scrollTop = 0) {
  return { scrollBy: vi.fn(), scrollTop } as unknown as HTMLElement & {
    scrollBy: ReturnType<typeof vi.fn>;
  };
}

function minimap(log: HTMLElement | null, over: Partial<Parameters<typeof Minimap>[0]> = {}) {
  return render(
    <Minimap
      current={1}
      layout={layout}
      log={{ current: log }}
      marks={outline.marks}
      scrollTop={0}
      sections={outline.sections}
      titles={titles}
      width={80}
      {...over}
    />,
  );
}

const slider = () => screen.getByRole("slider", { name: "Conversation minimap" });
let pen: Pen;

beforeEach(() => {
  pen = new Pen();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(
    pen as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(COLUMN);
  vi.stubGlobal("Path2D", class {});
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});

describe("the minimap's slider", () => {
  it("is the box over what the log shows, saying how far down the reader is and in which section", () => {
    minimap(logAt(), { scrollTop: MAX / 2 });
    expect(slider().getAttribute("aria-valuenow")).toBe("50");
    expect(slider().getAttribute("aria-valuetext")).toBe(`50%, ${titles[1]}`);
    expect(slider().style.height).toBe(`${VIEW / 10}px`);
    expect(slider().style.top).toBe(`${MAX / 2 / 10}px`);
  });

  it("is never shorter than the cursor's minimum, a short view or not", () => {
    minimap(logAt(), { layout: { ...layout, view: 100 } });
    expect(slider().style.height).toBe(`${CURSOR_MIN}px`);
  });

  it("scrolls the map with the log: the cursor runs from the column's top to its bottom", () => {
    // A 10 000 px log at 0.1 is a 1 000 px map in a 300 px column.
    const tall: LogLayout = { ...layout, height: 10_000 };
    const max = 10_000 - VIEW;
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(300);
    const at = (scrollTop: number) => {
      const { unmount } = minimap(logAt(), { layout: tall, scrollTop });
      const top = Number.parseFloat(slider().style.top);
      unmount();
      return top;
    };
    expect(at(0)).toBe(0);
    expect(at(max)).toBeCloseTo(300 - VIEW / 10);
    expect(at(max / 2)).toBeCloseTo((300 - VIEW / 10) / 2);
  });

  it("names only the percentage above the first section", () => {
    minimap(logAt(), { current: -1 });
    expect(slider().getAttribute("aria-valuetext")).toBe("0%");
  });

  it("moves the log a tenth of the view on an arrow, to either end on Home and End, and never past them", () => {
    const log = logAt(300);
    minimap(log);
    fireEvent.keyDown(slider(), { key: "ArrowDown" });
    expect(log.scrollTop).toBe(340);
    fireEvent.keyDown(slider(), { key: "End" });
    expect(log.scrollTop).toBe(MAX);
    fireEvent.keyDown(slider(), { key: "PageDown" });
    expect(log.scrollTop).toBe(MAX);
    fireEvent.keyDown(slider(), { key: "Home" });
    expect(log.scrollTop).toBe(0);
    fireEvent.keyDown(slider(), { key: "PageUp" });
    expect(log.scrollTop).toBe(0);
  });

  it("leaves a key it does not take to the browser", () => {
    const log = logAt(300);
    minimap(log);
    expect(fireEvent.keyDown(slider(), { key: "a" })).toBe(true);
    expect(fireEvent.keyDown(slider(), { key: "ArrowDown" })).toBe(false);
  });
});

describe("the minimap's map", () => {
  function press(target: Element, clientY: number, button = 0) {
    Object.defineProperty(target, "setPointerCapture", { configurable: true, value: vi.fn() });
    fireEvent.pointerDown(target, { button, clientY, pointerId: 1 });
  }

  it("scrolls the log to centre the box where the map was pressed, away from the box", () => {
    const log = logAt();
    const { container } = minimap(log);
    // 50 map px is log px 500; the box (VIEW tall) centres there: its top at 500 - VIEW/2.
    press(container.firstElementChild as Element, 50);
    expect(log.scrollTop).toBe(500 - VIEW / 2);
  });

  it("keeps the box where it was taken when it is pressed on it, and ignores a button but the first", () => {
    const log = logAt(500);
    const { container } = minimap(log, { scrollTop: 500 });
    const map = container.firstElementChild as Element;
    // The box spans 50..90 map px; a press 10 px into it holds it there, a drag to 20 puts its top at 10 (log 100).
    press(map, 60);
    expect(log.scrollTop).toBe(500);
    fireEvent.pointerMove(map, { clientY: 20 });
    expect(log.scrollTop).toBe(100);
    fireEvent.pointerUp(map);
    fireEvent.pointerMove(map, { clientY: 80 });
    expect(log.scrollTop).toBe(100);
    press(map, 90, 2);
    expect(log.scrollTop).toBe(100);
  });

  it("maps a press and a drag through the scrolled map", () => {
    const tall: LogLayout = { ...layout, height: 10_000 };
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(300);
    const log = logAt(9_600);
    const { container } = minimap(log, { layout: tall, scrollTop: 9_600 });
    const map = container.firstElementChild as Element;
    // At the end the map is shifted 700 px: map px 100 is 800 on the whole map, log px 8000, centred: 8000 - 200.
    press(map, 100);
    expect(log.scrollTop).toBe(7_800);
    // The cursor landed at map px 211.25 (ratio 0.8125 of 260 travel); a drag of 10 px moves it to 221.25.
    fireEvent.pointerMove(map, { clientY: 110 });
    expect(log.scrollTop).toBeCloseTo((221.25 / 260) * 9_600);
  });

  it("scrolls the log by the wheel, a line counting forty pixels", () => {
    const log = logAt();
    const { container } = minimap(log);
    fireEvent.wheel(container.firstElementChild as Element, { deltaMode: 1, deltaY: 3 });
    expect(log.scrollBy).toHaveBeenCalledWith({ top: 120 });
  });

  it("names the section under the pointer beside the map, and drops the name when it leaves", () => {
    const { container } = minimap(logAt());
    const map = container.firstElementChild as Element;
    fireEvent.pointerMove(map, { clientY: 25 });
    expect(screen.getByText(titles[1] ?? "")).toBeTruthy();
    fireEvent.pointerLeave(map);
    expect(screen.queryByText(titles[1] ?? "")).toBeNull();
  });

  it("names nothing for a section without a title", () => {
    const { container } = minimap(logAt(), { titles: outline.sections.map(() => "") });
    fireEvent.pointerMove(container.firstElementChild as Element, { clientY: 25 });
    expect(container.querySelectorAll(".truncate")).toHaveLength(0);
  });

  it("does nothing on a press or a key while the log is not there yet", () => {
    const { container } = minimap(null);
    press(container.firstElementChild as Element, 150);
    expect(fireEvent.keyDown(slider(), { key: "ArrowDown" })).toBe(true);
  });
});

describe("the minimap's canvas", () => {
  it("draws only the visible slice of a long paragraph and no distant history when it scrolls", () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(100);
    const marks: NavMark[] = Array.from({ length: 600 }, (_, i) => ({
      key: `history-${i}`,
      kind: "done",
      section: 0,
    }));
    marks.push({ key: "tall", kind: "update", section: 0 });
    const boxes = new Map(
      marks.map((mark, i) => [
        mark.key,
        i === 600 ? { height: 40_000, top: 60_000 } : { height: 100, top: i * 100 },
      ]),
    );
    const readBox = vi.spyOn(boxes, "get");
    const long = { ...layout, boxes, height: 100_000 };
    const props = {
      current: -1,
      layout: long,
      log: { current: logAt() },
      marks,
      sections: [],
      titles: [],
      width: 80,
    };
    const { rerender } = render(<Minimap {...props} scrollTop={0} />);
    expect(pen.shapes.length).toBeGreaterThan(0);
    expect(pen.shapes.length).toBeLessThanOrEqual(11);
    readBox.mockClear();
    pen.rects.length = 0;
    pen.shapes.length = 0;

    rerender(<Minimap {...props} scrollTop={79_000} />);
    expect(pen.cleared).toHaveLength(2);
    expect(pen.shapes).toHaveLength(0);
    expect(pen.rects.length).toBeGreaterThan(50);
    expect(pen.rects.length).toBeLessThan(450);
    expect(readBox.mock.calls.length).toBeLessThan(30);
  });

  it("keeps a glyph crossing the viewport edge even when its row ends above it", () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(100);
    const marks: NavMark[] = ["hidden", "crossing", "visible"].map((key) => ({
      key,
      kind: "done",
      section: 0,
    }));
    const boxes = new Map([
      ["hidden", { height: 10, top: 800 }],
      ["crossing", { height: 10, top: 950 }],
      ["visible", { height: 10, top: 1100 }],
    ]);
    // At End the 200 px minimap is shifted 100 px into the 100 px column.
    minimap(logAt(), {
      layout: { ...layout, boxes, height: 2_000 },
      look: "blocks",
      marks,
      scrollTop: 1_600,
    });
    expect(pen.translations.map(([, y]) => y)).toEqual([-5, 10]);
  });

  it("is drawn at the device's pixel ratio over the whole column", () => {
    vi.stubGlobal("devicePixelRatio", 2);
    const { container } = minimap(logAt());
    const canvas = container.querySelector("canvas") as HTMLCanvasElement;
    expect([canvas.width, canvas.height]).toEqual([160, COLUMN * 2]);
    expect(pen.transforms).toEqual([[2, 0, 0, 2, 0, 0]]);
    expect(pen.cleared).toEqual([[0, 0, 80, COLUMN]]);
  });

  it("is drawn in the page's colour tokens, and again when the theme changes them", async () => {
    document.documentElement.style.setProperty("--nav-done", "rgb(1, 2, 3)");
    minimap(logAt());
    expect(pen.rects.some((r) => r.style === "rgb(1, 2, 3)")).toBe(true);
    pen.rects.length = 0;
    act(() => {
      document.documentElement.style.setProperty("--nav-done", "rgb(9, 8, 7)");
    });
    await waitFor(() => expect(pen.rects.some((r) => r.style === "rgb(9, 8, 7)")).toBe(true));
    document.documentElement.style.removeProperty("--nav-done");
  });

  it("draws nothing while the column has no height", () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(0);
    minimap(logAt());
    expect(pen.transforms).toEqual([]);
  });
});

describe("the minimap filling its column", () => {
  /** A log `height` tall showing `view` of it, read live as the minimap reads it. */
  function logOf(height: number, view: number) {
    return {
      clientHeight: view,
      scrollBy: vi.fn(),
      scrollHeight: height,
      scrollTop: 0,
    } as unknown as HTMLElement;
  }

  it("reads the page above while the map of the pages held is shorter than the column", () => {
    const loadEarlier = vi.fn();
    // A 400 px log that fits its view is a 24 px map (the cursor) in a COLUMN px column.
    minimap(logOf(VIEW, VIEW), { loadEarlier });
    expect(COLUMN).toBeGreaterThan(CURSOR_MIN);
    expect(loadEarlier).toHaveBeenCalledOnce();
  });

  it("reads nothing once the map fills the column", () => {
    const loadEarlier = vi.fn();
    // (HEIGHT - VIEW) / 10 of scroll range plus a VIEW / 10 cursor: exactly COLUMN.
    minimap(logOf(HEIGHT, VIEW), { loadEarlier });
    expect(loadEarlier).not.toHaveBeenCalled();
  });

  it("asks again when a landed page still leaves the map short, and stops once it fills", () => {
    const held = { clientHeight: VIEW, scrollBy: vi.fn(), scrollHeight: VIEW, scrollTop: 0 };
    const log = held as unknown as HTMLElement;
    const first = vi.fn();
    const { rerender } = minimap(log, { loadEarlier: first });
    expect(first).toHaveBeenCalledOnce();
    const at = (loadEarlier: (() => void) | undefined) =>
      rerender(
        <Minimap
          current={1}
          layout={layout}
          log={{ current: log }}
          loadEarlier={loadEarlier}
          marks={outline.marks}
          scrollTop={0}
          sections={outline.sections}
          titles={titles}
          width={80}
        />,
      );
    // While the page is read there is nothing to ask; once it lands the log is read live, before `layout` catches up.
    at(undefined);
    held.scrollHeight = VIEW * 2;
    const second = vi.fn();
    at(second);
    expect(second).toHaveBeenCalledOnce();
    at(undefined);
    held.scrollHeight = HEIGHT;
    const third = vi.fn();
    at(third);
    expect(third).not.toHaveBeenCalled();
  });
});
