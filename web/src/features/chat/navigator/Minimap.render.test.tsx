import type { LogLayout } from "@overlord/core/chat/navigator/layout";
import { outlineOfEntries, sampleEntries } from "@overlord/core/chat/navigator/sample";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Pen } from "@/test/pen";
import { Minimap } from "./Minimap";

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
      log={log}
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

  it("draws the log's rows under the part of the conversation it has not loaded, the box as tall as it shows of the whole", () => {
    // The log holds the last half of the session file's lines: the conversation is twice its height.
    const { container } = minimap(logAt(), { held: { above: 500, lines: 1_000 }, scrollTop: MAX });
    expect(slider().style.height).toBe(`${VIEW / 20}px`);
    expect(slider().style.top).toBe(`${COLUMN / 2 + MAX / 20}px`);
    const unloaded = container.querySelector<HTMLElement>("[data-unloaded]");
    expect(unloaded?.style.height).toBe(`${COLUMN / 2}px`);
  });

  it("keeps the box's size when the log holds less of the same conversation", () => {
    // The same 1000-line session, read again as a page half as long: the box stays the share of the whole it shows.
    const half: LogLayout = {
      ...layout,
      boxes: new Map([...layout.boxes].slice(outline.marks.length / 2)),
      height: HEIGHT / 2,
    };
    const whole = minimap(logAt(), { held: { above: 500, lines: 1_000 } });
    const tall = slider().style.height;
    whole.unmount();
    minimap(logAt(), { held: { above: 750, lines: 1_000 }, layout: half });
    expect(slider().style.height).toBe(tall);
  });

  it("scrolls to the log's first row when the band above it is pressed", () => {
    const log = logAt(MAX);
    const { container } = minimap(log, { held: { above: 500, lines: 1_000 }, scrollTop: MAX });
    Object.defineProperty(container.firstElementChild, "setPointerCapture", {
      configurable: true,
      value: vi.fn(),
    });
    fireEvent.pointerDown(container.firstElementChild as Element, {
      button: 0,
      clientY: 5,
      pointerId: 1,
    });
    expect(log.scrollTop).toBe(0);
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
