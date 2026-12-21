import type { ResolvedFile } from "@overlord/api/files/resolve";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { dockSearch } from "@overlord/core/dock/search";
import { currentFile, storageKey } from "@overlord/core/dock/state";
import { BLOCK, type TokenLine } from "@overlord/core/files/highlight/protocol";
import type { OpenParam } from "@overlord/core/files/search";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { FileLinksProvider, FileOpener } from "@/components/atoms/FileLink";
import { Markdown, type MarkdownImage } from "@/components/organisms/Markdown";
import { DockFrame } from "@/features/dock/Dock";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { stubMatchMedia } from "@/test/matchMedia";
import { NumberedLines } from "./FileBody";

const NOTES = "/state/shared/notes.md";
const CODE = "/work/src/a.ts";
const BLOB = "/work/out.bin";
const JSON_FILE = "/work/a.json";
const LOG = "/work/run.log";
const PICTURE = "/work/Shot.png";
const DOC = "/state/docs/reports/report.md";
const DOC_NOTES = "/state/docs/reports/notes.md";
const AT_LIMIT = "/work/at-limit.bin";
const OVER_LIMIT = "/work/over-limit.bin";
const LARGE_LOG = "/work/large.log";
const DOWNLOAD_LIMIT = 175 * 1024 * 1024;
const REPORT = [
  "# Report",
  "",
  "Jump to [the end](#the-end), [hosts](../../../etc/hosts), [notes](notes.md#top), [the full shot](assets/full.png) or [the web](https://example.com/x).",
  "",
  "| | |",
  "|---|---|",
  "| ![before](assets/before.png) | ![after](./assets/my%20after.png) |",
  "",
  "![gone](assets/gone.png)",
  "",
  "## The end",
  "",
  "Done.",
].join("\n");
const Thumb: MarkdownImage = ({ name, src }) => <img alt={name} src={src} />;

const WIDE = "/state/docs/design/wide.md";

/** What overlordd answers for each file the panel reads. */
const FILES: Record<
  string,
  { kind: string; body: string; truncated?: boolean; size?: number; downloadLimit?: number }
> = {
  [BLOB]: { body: "\u0000\u0001", kind: "binary" },
  [AT_LIMIT]: { body: "", downloadLimit: DOWNLOAD_LIMIT, kind: "binary", size: DOWNLOAD_LIMIT },
  [OVER_LIMIT]: {
    body: "",
    downloadLimit: DOWNLOAD_LIMIT,
    kind: "binary",
    size: DOWNLOAD_LIMIT + 1,
  },
  [LARGE_LOG]: {
    body: "started\n",
    downloadLimit: DOWNLOAD_LIMIT,
    kind: "text",
    size: DOWNLOAD_LIMIT + 1,
    truncated: true,
  },
  [CODE]: { body: "one\ntwo\nthree\nfour\n", kind: "code" },
  [JSON_FILE]: { body: '{"a": [1, 2],\n"b": 3}', kind: "json" },
  [LOG]: { body: "started\nfailed\n", kind: "text" },
  [NOTES]: { body: "# Notes\n\nHello **there**.\n", kind: "markdown", truncated: true },
  [PICTURE]: { body: "\u0089PNG", kind: "image" },
  [DOC]: { body: REPORT, kind: "markdown" },
  [DOC_NOTES]: { body: "# Notes\n", kind: "markdown" },
  [WIDE]: {
    body: [
      "# Wide",
      "",
      "| a | b | c |",
      "|---|---|---|",
      `| ${"x".repeat(200)} | ${"y".repeat(200)} | ${"z".repeat(200)} |`,
      "",
      "```ts",
      `const line = "${"w".repeat(300)}";`,
      "```",
    ].join("\n"),
    kind: "markdown",
  },
};

const PROJECT = "/test/workspace";

/** The file the dock's Files tab shows, as `path:line`, or `none`. */
function Shown() {
  const open = currentFile(useDock().state.files);
  return <output data-testid="open">{open === null ? "none" : `${open.file}:${open.line}`}</output>;
}

/** The shell's dock around a chat stand-in, at a URL naming `start` as a link to the file would. */
function renderDock(start: OpenParam | null = null) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main={null} project={PROJECT}>
        <DockFrame>
          <div data-testid="chat">
            <textarea aria-label="Draft" defaultValue="half-written" />
          </div>
          <Shown />
        </DockFrame>
      </DockProvider>
    ),
    validateSearch: dockSearch,
  });
  const search =
    start === null
      ? ""
      : `?${new URLSearchParams({ file: start.file, ...(start.line === null ? {} : { line: String(start.line) }) }).toString()}`;
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [`/${search}`] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return router;
}

/** jsdom lays nothing out: the frame is `total` px wide, the dock as wide as its style says, its right edge the frame's. */
function layOut(total: number): void {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    const width = this.dataset.testid === "dock" ? Number.parseFloat(this.style.width) || 0 : total;
    return DOMRect.fromRect({ height: 800, width, x: total - width });
  });
}

/** The dock's remembered width, as this browser stored it for the workspace. */
const storedWidth = () =>
  JSON.parse(localStorage.getItem(storageKey(PROJECT)) ?? "{}").width as number | null | undefined;

beforeEach(() => {
  serve({
    "GET /api/snapshot": () => fixture,
    "GET /api/files/read": ({ query }) => {
      const file = FILES[query.path ?? ""];
      if (file === undefined) {
        return Response.json({ error: "outside the readable roots" }, { status: 403 });
      }
      return new Response(file.body, {
        headers: {
          "last-modified": new Date(Date.UTC(2026, 10, 27, 10, 50)).toUTCString(),
          "x-overlord-kind": file.kind,
          "x-overlord-size": String(file.size ?? file.body.length),
          "x-overlord-truncated": file.truncated === true ? "1" : "0",
          ...(file.downloadLimit === undefined
            ? {}
            : { "x-overlord-download-limit": String(file.downloadLimit) }),
        },
      });
    },
  });
});

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("a path in a session's message", () => {
  const resolved = (path: string, file: string, line: number | null): ResolvedFile => ({
    kind: "code",
    line,
    path,
    resolved: file,
    size: 10,
  });

  it("links only the paths overlordd resolved, inline code or plain text, and opens one with its line", async () => {
    const open = vi.fn();
    render(
      <FileOpener value={open}>
        <FileLinksProvider resolved={new Map([["src/a.ts:3", resolved("src/a.ts:3", CODE, 3)]])}>
          <Markdown image={Thumb} text={"See `src/a.ts:3`, src/a.ts:3 and `src/gone.ts`."} />
        </FileLinksProvider>
      </FileOpener>,
    );
    const links = screen.getAllByRole("button", { name: /src\/a\.ts:3/u });
    expect(links).toHaveLength(2);
    expect(screen.getByText("src/gone.ts").closest("button")).toBeNull();
    await userEvent.click(links[0] as HTMLElement);
    expect(open).toHaveBeenCalledWith(expect.objectContaining({ line: 3, resolved: CODE }));
  });

  it("stays plain text outside a chat, where nothing could open it", () => {
    render(<Markdown image={Thumb} text={"See `src/a.ts:3`."} />);
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("a Markdown file's relative pictures and links", () => {
  /** The `path` an image route URL asks for. */
  const asked = (img: HTMLElement): string | null =>
    new URL(img.getAttribute("src") ?? "", "http://workspace.test").searchParams.get("path");

  it("embeds each picture from the file's folder, `./` and `%20` included, and a click opens the viewer", async () => {
    layOut(1400);
    renderDock({ file: DOC, line: null });
    const panel = await screen.findByRole("region", { name: "File report.md" });
    const before = await within(panel).findByAltText("before");
    expect(asked(before)).toBe("/state/docs/reports/assets/before.png");
    expect(before.getAttribute("loading")).toBe("lazy");
    expect(asked(within(panel).getByAltText("after"))).toBe(
      "/state/docs/reports/assets/my after.png",
    );
    expect(within(panel).queryByRole("link", { name: "before" })).toBeNull();
    await userEvent.click(within(panel).getByRole("button", { name: "Open before full size" }));
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("shows a picture linked by a text link inline, the words as its caption", async () => {
    layOut(1400);
    renderDock({ file: DOC, line: null });
    const panel = await screen.findByRole("region", { name: "File report.md" });
    const shot = await within(panel).findByAltText("the full shot");
    expect(asked(shot)).toBe("/state/docs/reports/assets/full.png");
    expect(within(panel).getByText("the full shot", { selector: "span" })).toBeTruthy();
  });

  it("says which picture could not load, with its alt text and path", async () => {
    layOut(1400);
    renderDock({ file: DOC, line: null });
    const panel = await screen.findByRole("region", { name: "File report.md" });
    fireEvent.error(await within(panel).findByAltText("gone"));
    const placeholder = within(panel).getByRole("img", {
      name: "gone: could not load /state/docs/reports/assets/gone.png",
    });
    expect(placeholder.textContent).toContain("/state/docs/reports/assets/gone.png");
  });

  it("opens a link to a file in the same panel, leaves one the panel may not read as words, and opens the web in a tab", async () => {
    layOut(1400);
    renderDock({ file: DOC, line: null });
    const panel = await screen.findByRole("region", { name: "File report.md" });
    const notes = await within(panel).findByRole("button", { name: /notes/u });
    expect(within(panel).queryByRole("button", { name: /hosts/u })).toBeNull();
    expect(within(panel).queryByRole("link", { name: /hosts/u })).toBeNull();
    expect(notes.closest("p")?.textContent).toContain("hosts,");
    const web = within(panel).getByRole("link", { name: "the web" });
    expect(web.getAttribute("target")).toBe("_blank");
    await userEvent.click(notes);
    expect(screen.getByTestId("open").textContent).toBe(`${DOC_NOTES}:null`);
    // The back arrow returns to the file being read.
    await userEvent.click(screen.getByRole("button", { name: "Back to the previous file" }));
    expect(screen.getByTestId("open").textContent).toBe(`${DOC}:null`);
    await userEvent.click(screen.getByRole("button", { name: "Forward to the next file" }));
    expect(screen.getByTestId("open").textContent).toBe(`${DOC_NOTES}:null`);
  });

  it("scrolls a #fragment link to its heading inside the file", async () => {
    const scrolled = vi.fn();
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled(this.textContent);
    };
    layOut(1400);
    renderDock({ file: DOC, line: null });
    const panel = await screen.findByRole("region", { name: "File report.md" });
    await userEvent.click(await within(panel).findByRole("link", { name: "the end" }));
    expect(scrolled).toHaveBeenCalledWith("The end");
    expect(screen.getByTestId("open").textContent).toBe(`${DOC}:null`);
  });
});

describe("the dock's Files tab", () => {
  it("opens beside the Dashboard with the file's facts and its rendered Markdown, the cut said so", async () => {
    layOut(1400);
    renderDock({ file: NOTES, line: null });
    const panel = await screen.findByRole("region", { name: "File notes.md" });
    expect(await within(panel).findByRole("heading", { name: "Notes" })).toBeTruthy();
    expect(within(panel).getByRole("status").textContent).toMatch(
      /^Markdown · 26 B · 3 lines · modified .+ · first 2 MB shown, download for the rest$/u,
    );
    expect(screen.getByRole("tab", { name: "Files" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tab", { name: "Dashboard" })).toBeTruthy();
    expect(screen.getByTestId("chat").parentElement?.classList.contains("hidden")).toBe(false);
    const download = within(panel).getByRole("link", { name: "Download" });
    expect(download.getAttribute("href")).toBe(
      `/api/files/read?path=${encodeURIComponent(NOTES)}&download=1`,
    );
  });

  it("numbers code, tints the named line, and copies the path", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    layOut(1400);
    renderDock({ file: CODE, line: 3 });
    const lines = await screen.findByTestId("file-lines");
    expect(lines.querySelectorAll("[data-line]")).toHaveLength(4);
    expect(lines.querySelector('[data-line="3"]')?.className).toContain("bg-warn-core/20");
    // jsdom has no Worker: the code stays plain.
    expect(lines.querySelector('span[style*="--hl-"]')).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Copy path" }));
    expect(writeText).toHaveBeenCalledWith(CODE);
  });

  it("goes full screen in the page's place, keeping the chat mounted, then back; Escape leaves full screen and keeps the file", async () => {
    layOut(1400);
    renderDock({ file: CODE, line: null });
    await screen.findByTestId("file-lines");
    await userEvent.click(screen.getByRole("button", { name: "Full screen" }));
    expect(screen.getByTestId("chat").parentElement?.classList.contains("hidden")).toBe(true);
    expect((screen.getByLabelText("Draft") as HTMLTextAreaElement).value).toBe("half-written");
    expect(screen.queryByTestId("dock-handle")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Side view" }));
    expect(screen.getByTestId("chat").parentElement?.classList.contains("hidden")).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "Full screen" }));
    fireEvent.keyDown(screen.getByRole("region", { name: "File a.ts" }), { key: "Escape" });
    expect(screen.getByRole("button", { name: "Full screen" })).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("region", { name: "File a.ts" }), { key: "Escape" });
    expect(screen.getByTestId("open").textContent).toBe(`${CODE}:null`);
    // From the tab strip too.
    await userEvent.click(screen.getByRole("button", { name: "Full screen" }));
    fireEvent.keyDown(screen.getByRole("tab", { name: "Files" }), { key: "Escape" });
    expect(screen.getByRole("button", { name: "Full screen" })).toBeTruthy();
    expect(screen.getByTestId("chat").parentElement?.classList.contains("hidden")).toBe(false);
  });

  it("closes from the tab strip with Delete, showing the Dashboard again and dropping the file from the URL", async () => {
    layOut(1400);
    const router = renderDock({ file: CODE, line: null });
    const files = await screen.findByRole("tab", { name: "Files" });
    fireEvent.keyDown(files, { key: "Delete" });
    await waitFor(() => expect(screen.queryByRole("tab", { name: "Files" })).toBeNull());
    const dashboard = screen.getByRole("tab", { name: "Dashboard" });
    expect(dashboard.getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(dashboard);
    expect(screen.getByTestId("open").textContent).toBe("none");
    await waitFor(() => expect(router.state.location.search).not.toHaveProperty("file"));
  });

  /**
   * The page must never crop its content sideways: a wide table, a long code line and a picture each fit the pane
   * (wrapping, or shrinking for the picture) in both modes, so nothing scrolls horizontally.
   */
  it("fits wide tables, code and pictures to its width, in Full screen too", async () => {
    layOut(1400);
    renderDock({ file: WIDE, line: null });
    const panel = await screen.findByRole("region", { name: "File wide.md" });
    const content = within(panel).getByLabelText("Content of wide.md");
    const table = await within(panel).findByRole("table");
    expect(table.parentElement?.className).toContain("my-(--chat-para)");
    expect(table.parentElement?.className).not.toContain("overflow-x-auto");
    expect(table.className).toContain("[overflow-wrap:anywhere]");
    const pre = content.querySelector("pre");
    expect(pre?.className).toContain("whitespace-pre-wrap");
    expect(pre?.className).not.toContain("overflow-x-auto");
    await userEvent.click(screen.getByRole("button", { name: "Full screen" }));
    expect(within(panel).getByRole("table").className).toContain("[overflow-wrap:anywhere]");
    // The dock's slot may shrink below its content: without it, a wide child widens the slot and the frame clips it.
    expect(screen.getByTestId("dock").parentElement?.className).toContain("min-w-0");
  });

  it("numbers a plain text file's lines", async () => {
    layOut(1400);
    renderDock({ file: LOG, line: null });
    const lines = await screen.findByTestId("file-lines");
    expect(lines.querySelector('[data-line="2"]')?.textContent).toBe("2failed");
  });

  it("shows a picture, which opens full size", async () => {
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:shot");
    vi.spyOn(URL, "revokeObjectURL").mockReturnValue(undefined);
    layOut(1400);
    renderDock({ file: PICTURE, line: null });
    expect(await screen.findByRole("button", { name: "Open shot.png full size" })).toBeTruthy();
  });

  it("numbers a JSON file as it is on disk, so its :line names the line the session meant", async () => {
    layOut(1400);
    renderDock({ file: JSON_FILE, line: 2 });
    const lines = await screen.findByTestId("file-lines");
    const target = lines.querySelector('[data-line="2"]');
    expect(target?.className).toContain("bg-warn-core/20");
    expect(target?.textContent).toBe('2"b": 3}');
  });

  it("opens in the sheet on a phone, with no Full screen, and the file stays open once the sheet closes", async () => {
    stubMatchMedia(true);
    renderDock({ file: CODE, line: null });
    const sheet = await screen.findByRole("dialog", { name: "Side panel" });
    await within(sheet).findByTestId("file-lines");
    expect(within(sheet).queryByRole("button", { name: "Full screen" })).toBeNull();
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByTestId("open").textContent).toBe(`${CODE}:null`);
  });

  it("offers downloads for a binary file at the server's maximum size", async () => {
    layOut(1400);
    renderDock({ file: AT_LIMIT, line: null });
    const attachment = await screen.findByRole("link", { name: "Download at-limit.bin" });
    const toolbar = screen.getByRole("link", { name: "Download" });
    const href = `/api/files/read?path=${encodeURIComponent(AT_LIMIT)}&download=1`;
    expect(attachment.getAttribute("href")).toBe(href);
    expect(toolbar.getAttribute("href")).toBe(href);
  });

  it.each([
    [OVER_LIMIT, "This file can't be shown here. It's too large to download."],
    [LARGE_LOG, /first 2 MB shown, file too large to download/u],
  ])("does not offer downloads for %s past the server limit", async (file, message) => {
    layOut(1400);
    renderDock({ file, line: null });
    expect(await screen.findByText(message)).toBeTruthy();
    expect(screen.queryByRole("link", { name: /Download/u })).toBeNull();
  });

  it("offers a binary file for download, and says why a refused one can't open", async () => {
    layOut(1400);
    renderDock({ file: BLOB, line: null });
    expect(
      await screen.findByText("This file can't be shown here. Download it to open it."),
    ).toBeTruthy();
    cleanup();
    renderDock({ file: "/etc/hosts", line: null });
    expect(
      await screen.findByText("This file can't be opened: outside the readable roots"),
    ).toBeTruthy();
  });
});

describe("NumberedLines with tokens", () => {
  const TEXT = Array.from({ length: BLOCK + 3 }, (_, i) => `line ${i + 1}`).join("\n");
  /** `n` lines from `start`, each `line` as a keyword and its number as foreground. */
  function coloured(start: number, n: number): TokenLine[] {
    return Array.from({ length: n }, (_, i) => [
      ["line", 4],
      [` ${start + i + 1}`, 0],
    ]);
  }

  it("colours the lines of the blocks that arrived, the rest plain", () => {
    render(<NumberedLines blocks={[coloured(0, BLOCK), undefined]} line={null} text={TEXT} />);
    const lines = screen.getByTestId("file-lines");
    expect(
      lines.querySelector('[data-line="1"] span[style*="--hl-token-keyword"]')?.textContent,
    ).toBe("line");
    const last = lines.querySelector(`[data-line="${BLOCK + 3}"]`);
    expect(last?.querySelector('span[style*="--hl-"]')).toBeNull();
    expect(last?.textContent).toBe(`${BLOCK + 3}line ${BLOCK + 3}`);
  });

  it("keeps the number, the tint and the scroll on the :line in a coloured block", () => {
    const scrolled = vi.fn();
    Reflect.set(Element.prototype, "scrollIntoView", scrolled);
    onTestFinished(() => {
      // jsdom has no scrollIntoView: leave the prototype as the other tests find it.
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    });
    render(
      <NumberedLines
        blocks={[coloured(0, BLOCK), coloured(BLOCK, 3)]}
        line={BLOCK + 2}
        text={TEXT}
      />,
    );
    const target = screen.getByTestId("file-lines").querySelector(`[data-line="${BLOCK + 2}"]`);
    expect(target?.className).toContain("bg-warn-core/20");
    expect(target?.querySelector('span[style*="--hl-token-keyword"]')).not.toBeNull();
    expect(target?.textContent).toBe(`${BLOCK + 2}line ${BLOCK + 2}`);
    expect(scrolled).toHaveBeenCalledOnce();
  });

  it("scrolls to a new :line of the same text", () => {
    const scrolled = vi.fn();
    Reflect.set(Element.prototype, "scrollIntoView", scrolled);
    onTestFinished(() => {
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    });
    const { rerender } = render(<NumberedLines line={2} text={TEXT} />);
    expect(scrolled).toHaveBeenCalledOnce();
    rerender(<NumberedLines line={BLOCK + 1} text={TEXT} />);
    expect(scrolled).toHaveBeenCalledTimes(2);
    expect(scrolled.mock.contexts[1]).toBe(
      screen.getByTestId("file-lines").querySelector(`[data-line="${BLOCK + 1}"]`),
    );
  });
});

describe("the dock's width", () => {
  const drawn = () => screen.getByTestId("dock").style.width;
  const handle = () => screen.findByRole("separator", { name: "Resize the side panel" });

  it("starts at 384 px and reports its share of the frame on the handle", async () => {
    layOut(1000);
    renderDock({ file: CODE, line: null });
    expect((await handle()).getAttribute("aria-valuenow")).toBe("38");
    expect(drawn()).toBe("384px");
  });

  it("draws a remembered width too wide for the frame so the page keeps its 400 px", async () => {
    localStorage.setItem(
      storageKey(PROJECT),
      JSON.stringify({
        active: "dashboard",
        artifact: null,
        files: null,
        folded: false,
        v: 1,
        width: 2000,
      }),
    );
    layOut(1000);
    renderDock();
    await handle();
    expect(drawn()).toBe("600px");
  });

  it("widens by arrow up to what leaves the page 400 px, narrows down to 320 px, and remembers it", async () => {
    layOut(1000);
    renderDock();
    const separator = await handle();
    for (let i = 0; i < 20; i += 1) {
      fireEvent.keyDown(separator, { key: "ArrowLeft" });
    }
    expect(drawn()).toBe("600px");
    fireEvent.keyDown(separator, { key: "ArrowRight" });
    expect(drawn()).toBe("584px");
    for (let i = 0; i < 30; i += 1) {
      fireEvent.keyDown(separator, { key: "ArrowRight" });
    }
    expect(drawn()).toBe("320px");
    await waitFor(() => expect(storedWidth()).toBe(320));
  });

  it("follows a drag of its edge, and remembers where it was let go", async () => {
    layOut(1000);
    renderDock();
    const separator = await handle();
    separator.setPointerCapture = vi.fn();
    separator.hasPointerCapture = () => true;
    fireEvent.pointerDown(separator, { pointerId: 1 });
    fireEvent.pointerMove(separator, { clientX: 500, pointerId: 1 });
    expect(drawn()).toBe("500px");
    // Nothing is stored while the pointer moves; letting go stores where it was.
    expect(storedWidth()).toBeNull();
    fireEvent.pointerMove(separator, { clientX: 100, pointerId: 1 });
    expect(drawn()).toBe("600px");
    fireEvent(separator, new Event("lostpointercapture", { bubbles: true }));
    await waitFor(() => expect(storedWidth()).toBe(600));
  });

  it("resizes for this visit only when the browser refuses its storage", async () => {
    const refuse = () => {
      throw new DOMException("refused", "QuotaExceededError");
    };
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(refuse);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(refuse);
    layOut(1000);
    renderDock();
    const separator = await handle();
    expect(drawn()).toBe("384px");
    fireEvent.keyDown(separator, { key: "ArrowLeft" });
    expect(drawn()).toBe("400px");
  });

  it("is a sheet, not a column, in a frame under 960 px", async () => {
    layOut(959);
    renderDock();
    expect(screen.queryByTestId("dock")).toBeNull();
  });
});

describe("the dock's tab switch", () => {
  /** Records each `animate` call; the runs end when the test says. */
  function stubAnimate() {
    const calls: { el: Element; frames: Keyframe[]; end: () => void }[] = [];
    Object.defineProperty(HTMLElement.prototype, "animate", {
      configurable: true,
      value(this: Element, frames: Keyframe[]) {
        let end: () => void = () => undefined;
        const finished = new Promise<void>((resolve) => {
          end = resolve;
        });
        calls.push({ el: this, end, frames });
        return { cancel: () => undefined, finished };
      },
    });
    onTestFinished(() => {
      Reflect.deleteProperty(HTMLElement.prototype, "animate");
    });
    return calls;
  }

  const panel = (name: string) => document.getElementById(`dock-panel-${name}`);

  it("fades the tab picked in from its side of the strip while the one left fades out of reach, then hides it", async () => {
    layOut(1400);
    renderDock({ file: CODE, line: null });
    await screen.findByTestId("file-lines");
    const calls = stubAnimate();
    await userEvent.click(screen.getByRole("tab", { name: "Dashboard" }));
    const files = panel("files");
    // The Dashboard sits left of Files in the strip: it comes in from the left, Files leaves to the right.
    expect(calls.find((c) => c.el === panel("dashboard"))?.frames[0]).toEqual({
      opacity: 0,
      transform: "translateX(-8px)",
    });
    expect(calls.find((c) => c.el === files)?.frames[1]).toEqual({
      opacity: 0,
      transform: "translateX(8px)",
    });
    expect(files?.classList.contains("hidden")).toBe(false);
    expect(files?.hasAttribute("inert")).toBe(true);
    expect(files?.getAttribute("aria-hidden")).toBe("true");
    for (const c of calls) {
      c.end();
    }
    await waitFor(() => expect(panel("files")?.classList.contains("hidden")).toBe(true));
    expect(panel("files")?.hasAttribute("inert")).toBe(false);
  });

  it("only fades for a reader who asked for less motion", async () => {
    const answer = window.matchMedia;
    vi.stubGlobal("matchMedia", (media: string) => ({
      ...answer(media),
      matches: media === "(prefers-reduced-motion: reduce)" || answer(media).matches,
    }));
    layOut(1400);
    renderDock({ file: CODE, line: null });
    await screen.findByTestId("file-lines");
    const calls = stubAnimate();
    await userEvent.click(screen.getByRole("tab", { name: "Dashboard" }));
    expect(calls.map((c) => c.frames.map((f) => f.transform))).toEqual([
      ["translateX(0px)", "none"],
      ["none", "translateX(0px)"],
    ]);
  });
});
