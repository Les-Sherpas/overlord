import { serve } from "@overlord/api/testing/fakeOverlordd";
import {
  outlineOfEntries,
  sampleEntries,
  turnsOfEntries,
} from "@overlord/core/chat/navigator/sample";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode, RefObject } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PAGE_MARGIN } from "@/components/organisms/PageHeader";
import { MINIMAP_MAX } from "./Minimap";
import type * as MeasureLog from "./measureLog";
import { useLogLayout, useScrollTop } from "./measureLog";
import { MINIMAP_GUTTER, Navigator, reserveOf } from "./Navigator";

vi.mock("./measureLog", async (original) => ({
  ...(await original<typeof MeasureLog>()),
  useLogLayout: vi.fn(),
  useScrollTop: vi.fn(),
}));

const entries = sampleEntries();
const turns = turnsOfEntries(entries);
const outline = outlineOfEntries(entries);

/** A log of `rows` measured as `gutter` wide on its left, `view` px tall. */
function measured(gutter: number, view = 400) {
  vi.mocked(useLogLayout).mockReturnValue({
    boxes: new Map(outline.marks.map((m, i) => [m.key, { height: 80, top: i * 100 }])),
    gutter,
    height: outline.marks.length * 100,
    view,
  });
  vi.mocked(useScrollTop).mockReturnValue(0);
}

/** A log that holds a row for every mark, and remembers where it was scrolled. */
function logWithRows() {
  const el = document.createElement("div");
  for (const mark of outline.marks) {
    const row = document.createElement("div");
    row.dataset.navKey = mark.key;
    el.append(row);
  }
  const scrollTo = vi.fn();
  Object.assign(el, { scrollTo });
  return { el, ref: { current: el } as RefObject<HTMLDivElement | null>, scrollTo };
}

function navigator(
  over: Partial<Parameters<typeof Navigator>[0]> = {},
  log: RefObject<HTMLDivElement | null> = logWithRows().ref,
) {
  const onButton = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrap = (children: ReactNode) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  render(
    wrap(
      <Navigator
        fluid={false}
        log={log}
        mode="contents"
        onButton={onButton}
        project="/p"
        session="Ada"
        streaming={new Set()}
        turns={turns}
        {...over}
      />,
    ),
  );
  return onButton;
}

beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  serve({
    "POST /api/sessions/:id/titles": () => ({ enabled: false, pending: 0, titles: [] }),
  });
});

describe("reserveOf", () => {
  it("keeps the text and the message box past the minimap and the page margin, or past the contents' gutter", () => {
    expect(reserveOf("minimap", 300, "column")).toBe(MINIMAP_MAX + PAGE_MARGIN);
    expect(reserveOf("minimap", MINIMAP_GUTTER, "column")).toBe(MINIMAP_GUTTER);
    expect(reserveOf("contents", 300, "column")).toBe(300);
    expect(reserveOf("contents", 90, "icons")).toBe(90);
  });

  it("reserves nothing behind the button", () => {
    expect(reserveOf("minimap", 10, "sheet")).toBe(0);
    expect(reserveOf("contents", 10, "sheet")).toBe(0);
  });
});

describe("the navigator", () => {
  it("publishes its column as `--nav-reserve` on the page's reading root, and withdraws it", () => {
    measured(300);
    const root = document.createElement("div");
    root.className = "reading";
    const { el, ref } = logWithRows();
    root.append(el);
    navigator({ mode: "minimap" }, ref);
    expect(root.style.getPropertyValue("--nav-reserve")).toBe(`${MINIMAP_MAX + PAGE_MARGIN}px`);
    cleanup();
    expect(root.style.getPropertyValue("--nav-reserve")).toBe("");
  });

  it("draws nothing, and no button, until the log is measured", () => {
    measured(300, 0);
    const onButton = navigator();
    expect(screen.queryByRole("navigation", { name: "Conversation navigator" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Contents of the conversation" })).toBeNull();
    expect(onButton).toHaveBeenLastCalledWith(false);
  });

  it("draws the contents in a gutter wide enough for their titles, a line jumping to its row", async () => {
    measured(300);
    const { el, ref, scrollTo } = logWithRows();
    const onButton = navigator({}, ref);
    const nav = screen.getByRole("navigation", { name: "Conversation navigator" });
    await userEvent.click(
      within(nav).getByRole("button", { name: /Your question: Is the minimap done/u }),
    );
    const line = outline.lines.find((l) => l.title === "Is the minimap done?");
    expect(scrollTo).toHaveBeenCalledOnce();
    expect(el.querySelector(`[data-nav-key="${line?.key}"]`)?.hasAttribute("data-flash")).toBe(
      true,
    );
    expect(onButton).toHaveBeenLastCalledWith(false);
  });

  it("draws the minimap instead when asked for it, its box a slider over the conversation", () => {
    measured(300);
    navigator({ mode: "minimap" });
    const nav = screen.getByRole("navigation", { name: "Conversation navigator" });
    expect(within(nav).getByRole("slider", { name: "Conversation minimap" })).toBeTruthy();
    expect(within(nav).queryByRole("button")).toBeNull();
  });

  it("keeps the contents as a spine of icons in a gutter too narrow for their titles", () => {
    measured(90);
    navigator();
    const nav = screen.getByRole("navigation", { name: "Conversation navigator" });
    const ask = within(nav).getByRole("button", {
      name: "The agent asks: titles by heuristics or by a model?",
    });
    expect(ask.textContent).toBe("");
  });

  it("does not keep requesting frames when the navigator has no frame to follow", () => {
    measured(300);
    // No motion column or hooks from a mounted minimap: the optional frame is the only possible request.
    const request = vi.spyOn(window, "requestAnimationFrame");
    navigator({ turns: [] });
    expect(request).not.toHaveBeenCalled();
  });

  it("reaches down to the composer: the column runs as far below the log as the panel does", () => {
    measured(300);
    const panel = document.createElement("div");
    const frame = document.createElement("div");
    panel.append(frame);
    vi.spyOn(panel, "getBoundingClientRect").mockReturnValue({ bottom: 700 } as DOMRect);
    vi.spyOn(frame, "getBoundingClientRect").mockReturnValue({ bottom: 640 } as DOMRect);
    navigator({ frame: { current: frame } });
    expect(screen.getByRole("navigation", { name: "Conversation navigator" }).style.bottom).toBe(
      "-60px",
    );
  });

  it("titles a line with the model's title once overlordd has it, the cut of its words before", async () => {
    measured(300);
    const user = outline.lines.find((l) => l.title === "Is the minimap done?");
    serve({
      "POST /api/sessions/:id/titles": () => ({
        enabled: true,
        pending: 0,
        titles: [{ key: user?.ref?.key, role: user?.ref?.role, title: "Minimap status" }],
      }),
    });
    navigator();
    expect(screen.getByRole("button", { name: /Is the minimap done/u })).toBeTruthy();
    await waitFor(() =>
      expect(screen.getByRole("button", { name: /Minimap status/u })).toBeTruthy(),
    );
  });
});

describe("the navigator in a gutter too narrow for any column", () => {
  beforeEach(() => measured(20));

  it("is a button that opens the contents in a sheet, and says the button shows", async () => {
    const onButton = navigator();
    expect(onButton).toHaveBeenLastCalledWith(true);
    expect(screen.queryByRole("navigation")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Contents of the conversation" }));
    const sheet = await screen.findByRole("dialog", { name: "Contents" });
    expect(within(sheet).getByRole("list", { name: "Legend" })).toBeTruthy();
    expect(within(sheet).getByText("Tap a line to jump to it.")).toBeTruthy();
  });

  it("closes the sheet and jumps to the row of the line tapped", async () => {
    const { ref, scrollTo } = logWithRows();
    navigator({}, ref);
    await userEvent.click(screen.getByRole("button", { name: "Contents of the conversation" }));
    const sheet = await screen.findByRole("dialog", { name: "Contents" });
    await userEvent.click(
      within(sheet).getByRole("button", { name: /Your question: Is the minimap done/u }),
    );
    expect(scrollTo).toHaveBeenCalledOnce();
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Contents" })).toBeNull());
  });

  it("is the button for the minimap too, as the minimap needs more room still", () => {
    measured(MINIMAP_GUTTER - 1);
    navigator({ mode: "minimap" });
    expect(screen.getByRole("button", { name: "Contents of the conversation" })).toBeTruthy();
    expect(screen.queryByRole("slider")).toBeNull();
  });

  it("offers nothing for a conversation with no section yet", () => {
    const onButton = navigator({ turns: [] });
    expect(screen.queryByRole("button")).toBeNull();
    expect(onButton).toHaveBeenLastCalledWith(false);
  });
});
