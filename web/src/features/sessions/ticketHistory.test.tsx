import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

const NOW = Date.parse("2026-12-08T17:00:00Z");

type Entry = {
  readonly id: number;
  readonly at: string;
  readonly kind: string;
  readonly tier: string;
  readonly text: string;
  readonly detail?: string;
  readonly by?: string;
  readonly data?: unknown;
};

/** The Tasks page with `fix-login`'s panel open; returns a way to publish the next snapshot. */
function drawPanel(head?: number) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = (historyHead: number | undefined) => {
    const subjects = fixture.table.subjects.map((s) =>
      s.slug === "fix-login" ? { ...s, history_head: historyHead } : s,
    );
    const snapshot = snapshotOf({ ...fixture, table: { ...fixture.table, subjects } });
    return (
      <QueryClientProvider client={client}>
        <SidebarProvider>
          <TicketsPage
            hrefOf={() => "#"}
            hrefOfTicket={() => "#"}
            now={NOW}
            readAt={NOW}
            onView={vi.fn()}
            open={vi.fn()}
            project="/test/workspace"
            show={vi.fn()}
            shown="fix-login"
            snapshot={snapshot}
            view={TICKETS_VIEW}
          />
        </SidebarProvider>
      </QueryClientProvider>
    );
  };
  const { rerender } = render(view(head));
  return {
    client,
    moveHead: (next: number) => rerender(view(next)),
    panel: screen.getByRole("region", { name: "Fix the login redirect" }),
  };
}

/** Route history pages using the same numeric cursors as the pagination assertions. */
function openPanel(pages: readonly Entry[][], head?: number): HTMLElement {
  serve({
    "GET /api/tickets/:slug/history": ({ query }) => {
      const index = Number(query.before ?? 0);
      return {
        entries: pages[index] ?? [],
        head: head ?? null,
        next_before: index + 1 < pages.length ? String(index + 1) : null,
      };
    },
  });
  return drawPanel(head).panel;
}

const entry = (partial: Partial<Entry> & Pick<Entry, "id">): Entry => ({
  at: "2026-12-08T16:00:00Z",
  kind: "note",
  text: "did a thing",
  tier: "milestone",
  ...partial,
});

afterEach(cleanup);

describe("the ticket's history", () => {
  it("draws its milestones newest first, a day header before each day", async () => {
    openPanel(
      [
        [
          entry({
            at: "2026-12-08T16:30:00Z",
            id: 4,
            text: "Server healthy through the load balancer.",
          }),
          entry({ at: "2026-12-07T10:00:00Z", id: 2, text: "Data copy verified." }),
          entry({ at: "2026-12-07T09:00:00Z", id: 1, kind: "created", text: "Task created." }),
        ],
      ],
      4,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    expect(await within(list).findByText("Server healthy through the load balancer.")).toBeTruthy();
    const texts = within(list)
      .getAllByRole("listitem")
      .map((li) => li.textContent ?? "");
    expect(texts.some((t) => t.startsWith("Today, "))).toBe(true);
    expect(texts.some((t) => t.startsWith("Yesterday, "))).toBe(true);
    expect(texts.findIndex((t) => t.includes("Server healthy"))).toBeLessThan(
      texts.findIndex((t) => t.includes("Data copy verified")),
    );
  });

  it("draws a merged pull request with its repository and number, and a summary revision's patch", async () => {
    openPanel(
      [
        [
          entry({
            at: "2026-12-08T16:30:00Z",
            data: {
              patch: { add: ["Data intact."], del: ["Cutover started."] },
              progress: [0.94, 0.99],
            },
            id: 3,
            kind: "summary",
            text: "Data intact.",
          }),
          entry({
            at: "2026-12-08T16:24:00Z",
            data: { pr: 593, repo: "acme/infra" },
            id: 2,
            kind: "pr_merged",
            text: "acme/infra #593 merged.",
          }),
        ],
      ],
      3,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    expect(await within(list).findByText("acme/infra #593")).toBeTruthy();
    expect(within(list).getByText("94% → 99%")).toBeTruthy();
    const patch = within(list).getByRole("button", { name: /What changed/u });
    expect(patch.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(patch);
    expect(patch.getAttribute("aria-expanded")).toBe("true");
    // Dropped sentences are struck through and labelled, added ones say so too.
    expect(within(list).getByText(/^removed:/u)).toBeTruthy();
    expect(within(list).getByText("Cutover started.")).toBeTruthy();
    expect(within(list).getByText(/^added:/u)).toBeTruthy();
  });

  it("folds a run of routine entries into one row that opens in place and closes again", async () => {
    openPanel(
      [
        [
          entry({ at: "2026-12-08T16:03:00Z", id: 4 }),
          entry({
            at: "2026-12-08T16:02:35Z",
            id: 3,
            kind: "unblocked",
            text: "No longer waiting on the main session.",
            tier: "routine",
          }),
          entry({
            at: "2026-12-08T16:01:47Z",
            id: 2,
            kind: "merge_ticket",
            text: "Merge ticket granted for acme/infra #593.",
            tier: "routine",
          }),
          entry({ at: "2026-12-08T15:26:59Z", id: 1, kind: "created" }),
        ],
      ],
      4,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    const fold = await within(list).findByRole("button", { name: /^2 routine events/u });
    expect(within(list).queryByText("Merge ticket granted for acme/infra #593.")).toBeNull();
    await userEvent.click(fold);
    // Opened in place: its entries show under the run's row, which now closes them.
    expect(await within(list).findByText("Merge ticket granted for acme/infra #593.")).toBeTruthy();
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    await userEvent.click(fold);
    expect(within(list).queryByText("Merge ticket granted for acme/infra #593.")).toBeNull();
  });

  it("says how long a block lasted, to its release", async () => {
    openPanel(
      [
        [
          entry({
            at: "2026-12-08T16:02:35Z",
            data: { kind: "main", on: "the main session" },
            id: 2,
            kind: "unblocked",
            text: "No longer waiting on the main session.",
            tier: "routine",
          }),
          entry({
            at: "2026-12-08T16:01:47Z",
            data: { kind: "main", on: "the main session" },
            id: 1,
            kind: "blocked",
            text: "Waiting on the main session.",
          }),
        ],
      ],
      2,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    expect(await within(list).findByText(/blocked 48s/u)).toBeTruthy();
  });

  it("never runs a note's HTML or a javascript: link: entries are rendered as sanitised Markdown", async () => {
    openPanel(
      [
        [
          entry({
            id: 1,
            text: "Merged [the PR](https://example.com/pr/1) <script>alert(1)</script>",
          }),
        ],
      ],
      1,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    const linked = await within(list).findByRole("link", { name: "the PR" });
    expect(linked.getAttribute("href")).toBe("https://example.com/pr/1");
    expect(list.querySelector("script")).toBeNull();
  });

  it("reads the older page when the reader reaches the end, down to the story's start", async () => {
    const calls: string[] = [];
    serve({
      "GET /api/tickets/:slug/history": ({ query }) => {
        calls.push(query.before ?? "first");
        return query.before === undefined
          ? {
              entries: [entry({ at: "2026-12-08T16:00:00Z", id: 2 })],
              head: 2,
              next_before: "cursor-1",
            }
          : {
              entries: [entry({ at: "2026-12-06T10:00:00Z", id: 1, kind: "created" })],
              head: 2,
              next_before: null,
            };
      },
    });
    const subjects: Record<string, unknown>[] = fixture.table.subjects.map((s) =>
      s.slug === "fix-login" ? { ...s, history_head: 2 } : s,
    );
    const snapshot = snapshotOf({ ...fixture, table: { ...fixture.table, subjects } });
    render(
      <QueryClientProvider client={new QueryClient()}>
        <SidebarProvider>
          <TicketsPage
            hrefOf={() => "#"}
            hrefOfTicket={() => "#"}
            now={NOW}
            readAt={NOW}
            onView={vi.fn()}
            open={vi.fn()}
            project="/test/workspace"
            show={vi.fn()}
            shown="fix-login"
            snapshot={snapshot}
            view={TICKETS_VIEW}
          />
        </SidebarProvider>
      </QueryClientProvider>,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    // jsdom lays nothing out, so reaching the end is a scroll event there: Home first, then End.
    list.focus();
    await userEvent.keyboard("{End}");
    await waitFor(() => expect(calls).toContain("cursor-1"));
    expect(await within(list).findByText(/^Start of the story,/u)).toBeTruthy();
  });

  it("draws a ticket with no history yet as empty, saying milestones will appear", async () => {
    openPanel([[]]);
    const list = await screen.findByRole("region", { name: /History/u });
    expect(
      await within(list).findByText(/Milestones and summary revisions appear here/u),
    ).toBeTruthy();
    expect(within(list).queryByRole("list")).toBeNull();
  });

  it("says a failed read failed, never that the history is empty, and reads again on Retry", async () => {
    let fail = true;
    serve({
      "GET /api/tickets/:slug/history": () =>
        fail
          ? Response.json({ error: "down" }, { status: 503 })
          : { entries: [entry({ id: 1, text: "Task created." })], head: 1, next_before: null },
    });
    const snapshot = snapshotOf(fixture);
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <SidebarProvider>
          <TicketsPage
            hrefOf={() => "#"}
            hrefOfTicket={() => "#"}
            now={NOW}
            readAt={NOW}
            onView={vi.fn()}
            open={vi.fn()}
            project="/test/workspace"
            show={vi.fn()}
            shown="fix-login"
            snapshot={snapshot}
            view={TICKETS_VIEW}
          />
        </SidebarProvider>
      </QueryClientProvider>,
    );
    const list = await screen.findByRole("region", { name: /History/u });
    expect(await within(list).findByText("Could not read the history.")).toBeTruthy();
    expect(within(list).queryByText(/appear here as the session works/u)).toBeNull();
    fail = false;
    await userEvent.click(within(list).getByRole("button", { name: "Retry" }));
    expect(await within(list).findByText("Task created.")).toBeTruthy();
  });

  it("keeps a reader scrolled down in place when an entry arrives live, and offers the way back", async () => {
    let head = 1;
    const pages: Entry[][] = [
      [entry({ at: "2026-12-08T16:00:00Z", id: 1, text: "Task created." })],
    ];
    serve({
      "GET /api/tickets/:slug/history": () => ({
        entries: pages[0] ?? [],
        head,
        next_before: null,
      }),
    });
    const snapshot = (h: number) =>
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "fix-login" ? { ...s, history_head: h } : s,
          ),
        },
      });
    const client = new QueryClient();
    const view = (h: number) => (
      <QueryClientProvider client={client}>
        <SidebarProvider>
          <TicketsPage
            hrefOf={() => "#"}
            hrefOfTicket={() => "#"}
            now={NOW}
            readAt={NOW}
            onView={vi.fn()}
            open={vi.fn()}
            project="/test/workspace"
            show={vi.fn()}
            shown="fix-login"
            snapshot={snapshot(h)}
            view={TICKETS_VIEW}
          />
        </SidebarProvider>
      </QueryClientProvider>
    );
    const { rerender } = render(view(head));
    const panel = screen.getByRole("region", { name: "Fix the login redirect" });
    const list = within(panel).getByRole("region", { name: /History/u });
    expect(await within(list).findByText("Task created.")).toBeTruthy();
    // A reader scrolled down: the scroll position is theirs, jsdom reports 0, so the pill waits for a real scroll.
    Object.defineProperty(list, "scrollTop", { configurable: true, value: 400, writable: true });
    list.dispatchEvent(new Event("scroll"));
    head = 2;
    pages[0] = [
      entry({ at: "2026-12-08T16:10:00Z", id: 2, text: "A live entry." }),
      ...(pages[0] ?? []),
    ];
    rerender(view(head));
    expect(await within(list).findByText("A live entry.")).toBeTruthy();
    // The pill is announced: it sits in a status region over the list, outside its scroll height.
    const status = within(panel).getByRole("status");
    const pill = await within(status).findByRole("button", { name: "1 new entry" });
    // Clicking it returns to the newest entry and takes the pill away.
    await userEvent.click(pill);
    await waitFor(() =>
      expect(within(status).queryByRole("button", { name: /new entr/u })).toBeNull(),
    );
    expect(list.scrollTop).toBe(0);
  });

  it.each([
    { hadOlder: true, trigger: "a moved head" },
    { hadOlder: true, trigger: "invalidation" },
    { hadOlder: false, trigger: "a moved head" },
    { hadOlder: false, trigger: "invalidation" },
  ])(
    "keeps the live and older entries when the reader reaches the end during $trigger (had older: $hadOlder)",
    async ({ hadOlder, trigger }) => {
      const refreshing = vi.fn();
      let releaseRefresh: () => void = () => {
        throw new Error("Missing history fixture resolver");
      };
      const pending = new Promise<void>((resolve) => {
        releaseRefresh = resolve;
      });
      const original = entry({ id: 2, text: "Previously newest." });
      const first = entry({ id: 1, text: "First entry." });
      let head = 2;
      const calls = serve({
        "GET /api/tickets/:slug/history": async ({ query }) => {
          if (query.before !== undefined) {
            return {
              entries: query.before === "3" ? [original, first] : [first],
              head,
              next_before: null,
            };
          }
          if (head === 3) {
            refreshing();
            await pending;
            return {
              entries: [entry({ id: 3, text: "Arrived while reading." })],
              head,
              next_before: "3",
            };
          }
          return {
            entries: hadOlder ? [original] : [original, first],
            head,
            next_before: hadOlder ? "2" : null,
          };
        },
      });
      const { client, moveHead } = drawPanel(head);
      const list = await screen.findByRole("region", { name: /History/u });
      await within(list).findByText("Previously newest.");
      head = 3;
      if (trigger === "a moved head") {
        moveHead(head);
      } else {
        act(() => {
          void client.invalidateQueries();
        });
      }
      await waitFor(() => expect(refreshing).toHaveBeenCalledOnce());
      fireEvent.scroll(list);
      fireEvent.scroll(list);
      releaseRefresh();
      await waitFor(() => {
        expect(calls.map(({ query }) => query.before)).toEqual([undefined, undefined, "3"]);
      });
      expect(await within(list).findByText("First entry.")).toBeTruthy();
      expect(within(list).getByText("Arrived while reading.")).toBeTruthy();
      expect(within(list).getByText("Previously newest.")).toBeTruthy();
    },
  );

  it("jumps to the actual start through three pages without more input", async () => {
    const panel = openPanel(
      [
        [entry({ id: 3, text: "Newest entry." })],
        [entry({ id: 2, text: "Middle entry." })],
        [entry({ id: 1, text: "First entry." })],
      ],
      3,
    );
    const list = within(panel).getByRole("region", { name: /History/u });
    await within(list).findByText("Newest entry.");
    Object.defineProperty(list, "scrollHeight", {
      get: () => (within(list).queryByText("First entry.") === null ? 600 : 1800),
    });
    await userEvent.click(within(panel).getByRole("button", { name: "Jump to start" }));
    expect(await within(list).findByText(/^Start of the story,/u)).toBeTruthy();
    expect(list.scrollTop).toBe(1800);
  });

  it("stops a jump when the reader goes back to the newest entries", async () => {
    const loadingMiddle = vi.fn();
    let finishMiddle: (() => void) | undefined;
    const pending = new Promise<void>((resolve) => {
      finishMiddle = resolve;
    });
    const calls = serve({
      "GET /api/tickets/:slug/history": async ({ query }) => {
        if (query.before === "1") {
          loadingMiddle();
          await pending;
          return {
            entries: [entry({ id: 2, text: "Middle entry." })],
            head: 3,
            next_before: "2",
          };
        }
        if (query.before === "2") {
          return { entries: [entry({ id: 1, text: "First entry." })], head: 3, next_before: null };
        }
        return { entries: [entry({ id: 3, text: "Newest entry." })], head: 3, next_before: "1" };
      },
    });
    const { panel } = drawPanel(3);
    const list = within(panel).getByRole("region", { name: /History/u });
    await within(list).findByText("Newest entry.");
    Object.defineProperty(list, "scrollHeight", { value: 1600 });
    await userEvent.click(within(panel).getByRole("button", { name: "Jump to start" }));
    await waitFor(() => expect(loadingMiddle).toHaveBeenCalledOnce());
    list.focus();
    await userEvent.keyboard("{Home}");
    finishMiddle?.();
    await within(list).findByText("Middle entry.");
    expect(list.scrollTop).toBe(0);
    expect(calls.map(({ query }) => query.before)).toEqual([undefined, "1"]);
  });

  it("keeps an expanded routine run open when a new routine event joins it", async () => {
    const routine = (id: number, text: string) => entry({ id, text, tier: "routine" });
    let entries = [routine(2, "Prepared the build."), routine(1, "Queued the build.")];
    serve({
      "GET /api/tickets/:slug/history": () => ({
        entries,
        head: entries[0]?.id,
        next_before: null,
      }),
    });
    const { moveHead } = drawPanel(2);
    const list = await screen.findByRole("region", { name: /History/u });
    const expanded = await within(list).findByRole("button", { name: /^2 routine events/u });
    await userEvent.click(expanded);
    expect(within(list).getByText("Queued the build.")).toBeTruthy();
    entries = [routine(3, "Started the build."), ...entries];
    moveHead(3);
    const fold = await within(list).findByRole("button", { name: /^3 routine events/u });
    expect(document.activeElement).toBe(fold);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    expect(within(list).getByText("Started the build.")).toBeTruthy();
    expect(within(list).getByText("Queued the build.")).toBeTruthy();
  });

  it("keeps focused controls and expansion as an older page and a live refresh extend a run", async () => {
    const routine = (id: number, text: string) => entry({ id, text, tier: "routine" });
    let head = 3;
    let newest = [
      { ...routine(3, "Prepared the build."), detail: "Checked the inputs." },
      routine(2, "Queued."),
    ];
    serve({
      "GET /api/tickets/:slug/history": ({ query }) => ({
        entries: query.before === undefined ? newest : [routine(1, "Received.")],
        head,
        next_before: query.before === undefined ? "1" : null,
      }),
    });
    const { moveHead } = drawPanel(head);
    const list = await screen.findByRole("region", { name: /History/u });
    const fold = await within(list).findByRole("button", { name: /^2 routine events/u });
    await userEvent.click(fold);
    fireEvent.scroll(list);
    expect(await within(list).findByRole("button", { name: /^3 routine events/u })).toBe(fold);
    expect(document.activeElement).toBe(fold);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    expect(within(list).getByText("Received.")).toBeTruthy();

    const details = within(list).getByRole("button", { name: "More" });
    await userEvent.click(details);
    head = 4;
    newest = [routine(4, "Started."), ...newest];
    moveHead(head);
    expect(await within(list).findByRole("button", { name: /^4 routine events/u })).toBe(fold);
    expect(document.activeElement).toBe(details);
    expect(details.getAttribute("aria-expanded")).toBe("true");
    expect(within(list).getByText("Checked the inputs.")).toBeTruthy();
    expect(within(list).getByText("Started.")).toBeTruthy();
  });

  it("keeps a focused fold open when a newer page clips its oldest member", async () => {
    const routine = (id: number, text: string) => entry({ id, text, tier: "routine" });
    const surviving = routine(2, "Prepared the build.");
    let entries = [surviving, routine(1, "Queued.")];
    serve({
      "GET /api/tickets/:slug/history": () => ({
        entries,
        head: entries[0]?.id,
        next_before: "1",
      }),
    });
    const { moveHead } = drawPanel(2);
    const list = await screen.findByRole("region", { name: /History/u });
    const fold = await within(list).findByRole("button", { name: /^2 routine events/u });
    await userEvent.click(fold);
    entries = [routine(3, "Started."), surviving];
    moveHead(3);
    expect(await within(list).findByText("Started.")).toBeTruthy();
    expect(document.activeElement).toBe(fold);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    expect(within(list).queryByText("Queued.")).toBeNull();
  });

  it("goes back to the newest entry with Home from the list", async () => {
    openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    const panel = screen.getByRole("region", { name: "Fix the login redirect" });
    const list = within(panel).getByRole("region", { name: /History/u });
    await within(list).findByText("Only entry.");
    const el = list as HTMLElement & { scrollTop: number };
    el.scrollTop = 900;
    list.focus();
    await userEvent.keyboard("{Home}");
    expect(el.scrollTop).toBe(0);
  });

  it("scrolls as one area with the facts on a phone: the panel's end reads the older page", async () => {
    // A phone: every media query answers, the narrow width's included.
    stubMatchMedia(true);
    const panel = openPanel(
      [[entry({ id: 2, text: "Newest entry." })], [entry({ id: 1, text: "Older entry." })]],
      2,
    );
    const list = within(panel).getByRole("region", { name: /History/u });
    await within(list).findByText("Newest entry.");
    expect(list.hasAttribute("tabindex")).toBe(false);
    // jsdom lays nothing out: any scroll of the panel's one scroller is a scroll to its end.
    panel.querySelector("[data-slot=ticket-scroller]")?.dispatchEvent(new Event("scroll"));
    expect(await within(list).findByText("Older entry.")).toBeTruthy();
  });
});

describe("the split between the summary and the history", () => {
  /** jsdom lays nothing out: the panel is 800px tall, the summary fits its content at 300px and holds 900px of it. */
  function layOut(): void {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(function (this: Element) {
      const slot = this.getAttribute("data-slot");
      return slot === "ticket-scroller" ? 800 : slot === "summary-scroller" ? 300 : 0;
    });
    vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
      return this.getAttribute("data-slot") === "summary-scroller" ? 900 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.dataset.slot === "summary-pane" ? 300 : 0;
    });
  }

  afterEach(() => vi.restoreAllMocks());

  const handleIn = (panel: HTMLElement) =>
    within(panel).getByRole("separator", { name: "Resize the summary" });
  const paneOf = (handle: HTMLElement) =>
    document.getElementById(handle.getAttribute("aria-controls") ?? "") as HTMLElement;

  it("moves with ↑ and ↓, goes to either end with Home and End, and stops there", async () => {
    layOut();
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    const handle = handleIn(panel);
    expect(handle.getAttribute("aria-orientation")).toBe("horizontal");
    expect(handle.getAttribute("aria-valuetext")).toBe("300 pixels");
    handle.focus();
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    expect(handle.getAttribute("aria-valuetext")).toBe("332 pixels");
    expect(paneOf(handle).style.height).toBe("332px");
    await userEvent.keyboard("{ArrowUp}");
    expect(handle.getAttribute("aria-valuetext")).toBe("316 pixels");
    await userEvent.keyboard("{Home}");
    expect(handle.getAttribute("aria-valuetext")).toBe("96 pixels");
    expect(handle.getAttribute("aria-valuenow")).toBe("12");
    await userEvent.keyboard("{ArrowUp}");
    expect(handle.getAttribute("aria-valuetext")).toBe("96 pixels");
    await userEvent.keyboard("{End}");
    // The history keeps its 200px floor under the summary.
    expect(handle.getAttribute("aria-valuetext")).toBe("600 pixels");
    expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
  });

  it("keeps the height the reader chose after a reload", async () => {
    layOut();
    const first = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(first).findByText("Only entry.");
    handleIn(first).focus();
    await userEvent.keyboard("{Home}{ArrowDown}");
    cleanup();
    const again = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(again).findByText("Only entry.");
    const handle = handleIn(again);
    expect(handle.getAttribute("aria-valuetext")).toBe("112 pixels");
    expect(paneOf(handle).style.height).toBe("112px");
  });

  it("follows a drag and keeps the height once the pointer lets go", async () => {
    layOut();
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    const handle = handleIn(panel);
    // jsdom has no pointer capture: the handle holds the pointer from its press until it lets go.
    let held = false;
    Object.assign(handle, {
      hasPointerCapture: () => held,
      setPointerCapture: () => {
        held = true;
      },
    });
    vi.spyOn(paneOf(handle), "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 100, 384, 300),
    );
    fireEvent.pointerDown(handle, { pointerId: 1 });
    fireEvent.pointerMove(handle, { clientY: 350, pointerId: 1 });
    expect(handle.getAttribute("aria-valuetext")).toBe("250 pixels");
    expect(window.localStorage.getItem("ticket.summary.height")).toBeNull();
    held = false;
    fireEvent.lostPointerCapture(handle, { pointerId: 1 });
    expect(JSON.parse(window.localStorage.getItem("ticket.summary.height") ?? "null")).toEqual({
      summary: 250,
    });
  });

  it("holds a remembered height taller than the panel now has so the history keeps its floor", async () => {
    layOut();
    window.localStorage.setItem("ticket.summary.height", JSON.stringify({ summary: 5000 }));
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    expect(paneOf(handleIn(panel)).style.height).toBe("600px");
  });

  it("fades the summary at the bottom while more of it is below", async () => {
    layOut();
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    expect(within(panel).getByTestId("summary-fade")).toBeTruthy();
  });

  it("draws no fade for a summary that fits", async () => {
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    expect(within(panel).queryByTestId("summary-fade")).toBeNull();
  });

  it("has no handle on a phone, where the panel is one scroller under a History band", async () => {
    stubMatchMedia(true);
    const panel = openPanel([[entry({ id: 1, text: "Only entry." })]], 1);
    await within(panel).findByText("Only entry.");
    expect(within(panel).queryByRole("separator", { name: "Resize the summary" })).toBeNull();
    expect(panel.querySelector("[data-slot=history-band]")?.textContent).toMatch(/History/u);
  });
});
