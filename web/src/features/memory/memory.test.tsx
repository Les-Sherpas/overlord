import type { MemoryRow, MemoryPage as Page } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import type { MemoryFilter } from "@overlord/core/memory/routeSearch";
import type { PanelLink } from "@overlord/core/panel/context";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { MemoryPage } from "./MemoryPage";

const PROJECT = "/test/workspace";

function row(over: Partial<MemoryRow> & Pick<MemoryRow, "id" | "source">): MemoryRow {
  return {
    deletable: over.source === "retain",
    lexical: null,
    rank: null,
    reference: `${over.source}#0`,
    rerank: null,
    rrf: null,
    score: null,
    subject: null,
    tags: [],
    text: `${over.source} text`,
    ts: 1_800_000_000,
    undeletableReason:
      over.source === "retain"
        ? null
        : "Indexed from a ticket: the next index pass would write it again.",
    vector: null,
    ...over,
  };
}

function page(rows: MemoryRow[], over: Partial<Page> = {}): Page {
  return {
    backend: "local",
    docs: rows.length,
    query: "",
    reason: null,
    rerank: null,
    rows,
    total: rows.length,
    vector: null,
    ...over,
  };
}

let calls: Call[];
let answer: (call: Call) => unknown;

beforeEach(() => {
  stubMatchMedia(false);
  window.localStorage.clear();
  calls = serve({
    "GET /api/memory": (call) => answer(call),
    "POST /api/memory/:id/delete": ({ params }) => ({ id: Number(params.id) }),
  });
});

const NO_FILTER: MemoryFilter = { range: "any", searched: "", sources: [] };
let filters: MemoryFilter[];

/** The page over a filter held as the route holds it: every change is kept in `filters` and comes back in. */
function Held({ initial }: { readonly initial: MemoryFilter }) {
  const [filter, setFilter] = useState(initial);
  return (
    <MemoryPage
      filter={filter}
      hrefOf={(link: PanelLink) =>
        `${link.to}?task=${"task" in link.search ? link.search.task : ""}`
      }
      onFilter={(next) => {
        filters.push(next);
        setFilter(next);
      }}
      open={vi.fn()}
      project={PROJECT}
      vocab={{}}
    />
  );
}

function renderPage(initial: MemoryFilter = NO_FILTER) {
  filters = [];
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <SidebarProvider>
        <Held initial={initial} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

const reads = () => calls.filter((c) => c.method === "GET");

describe("MemoryPage", () => {
  it("lists rows, shows a task's link once and says why a derived row stays on a tap", async () => {
    answer = () =>
      page([
        row({ id: 2, source: "retain" }),
        row({ id: 1, reference: "ticket#fix-merge/summary", source: "note", subject: "fix-merge" }),
      ]);
    renderPage();
    const list = await screen.findByRole("list", { name: "Memory rows" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.queryByText(/Only retained rows can be deleted/)).toBeNull();
    expect(within(list).getByRole("link", { name: "fix-merge" }).getAttribute("href")).toBe(
      "/tasks?task=fix-merge",
    );
    expect(within(list).queryByText("ticket#fix-merge/summary")).toBeNull();
    expect(within(list).getAllByRole("button", { name: /Delete memory row/ })).toHaveLength(1);
    expect(within(list).getByText("Note")).toBeTruthy();
    expect(within(list).getByText("Retained")).toBeTruthy();
    expect(screen.queryByText(/next index pass/)).toBeNull();
    const why = within(list).getByRole("button", { name: "Why it stays" });
    expect(why.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(why);
    expect(why.getAttribute("aria-expanded")).toBe("true");
    expect(within(list).getByText(/next index pass would write it again/)).toBeTruthy();
  });

  it("says a cut list is cut and loads the next page after the rows it holds", async () => {
    const first = Array.from({ length: 20 }, (_, i) => row({ id: 100 - i, source: "retain" }));
    const second = Array.from({ length: 5 }, (_, i) => row({ id: 80 - i, source: "retain" }));
    answer = ({ query }) =>
      query.offset === "20" ? page(second, { total: 25 }) : page(first, { total: 25 });
    renderPage();
    expect(await screen.findByText("20 of 25 rows, newest first")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show 5 more" }));
    expect(await screen.findByText("25 rows, newest first")).toBeTruthy();
    expect(reads().at(-1)?.query.offset).toBe("20");
    expect(
      within(screen.getByRole("list", { name: "Memory rows" })).getAllByRole("listitem"),
    ).toHaveLength(25);
    expect(screen.queryByRole("button", { name: /Show \d+ more/ })).toBeNull();
  });

  it("starts the list over when a filter changes", async () => {
    answer = ({ query }) =>
      query.source === "retain"
        ? page([row({ id: 9, source: "retain" })])
        : page(
            Array.from({ length: 20 }, (_, i) => row({ id: 100 - i, source: "note" })),
            { total: 25 },
          );
    renderPage();
    await screen.findByText("20 of 25 rows, newest first");
    await userEvent.click(screen.getByRole("button", { name: "Retained" }));
    expect(await screen.findByText("1 row, newest first · Retained")).toBeTruthy();
    expect(reads().at(-1)?.query.offset).toBeUndefined();
  });

  it("says in words how a hit ranked and keeps the numbers behind Why", async () => {
    answer = ({ query }) =>
      query.q === "guard"
        ? page(
            [
              row({
                id: 3,
                lexical: { rank: 1, score: -2.5 },
                rank: 1,
                score: 0.0164,
                source: "note",
                vector: { rank: 2, score: 0.7 },
              }),
            ],
            { query: "guard", vector: "skipped: memory.embedder is off" },
          )
        : page([]);
    renderPage();
    await screen.findByText("No rows");
    await userEvent.type(screen.getByLabelText("Search memory"), "guard");
    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(await screen.findByText("matched words #1 · meaning #2")).toBeTruthy();
    expect(screen.queryByText(/bm25/)).toBeNull();
    expect(
      screen.getByText(/1 hit for “guard” · meaning search off: memory.embedder is off/),
    ).toBeTruthy();
    expect(reads().at(-1)?.query.q).toBe("guard");
    await userEvent.click(screen.getByRole("button", { name: "Why" }));
    expect(screen.getByText(/bm25 -2.50 · cosine 0.70/)).toBeTruthy();
    // A hit that cannot be deleted says so without the Why: its reason is one tap, beside the scores.
    expect(screen.queryByText(/next index pass would write it again/)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Why it stays" }));
    expect(screen.getByText(/next index pass would write it again/)).toBeTruthy();
    expect(filters.at(-1)?.searched).toBe("guard");
  });

  it("clears the search from inside the box and keeps the cursor there", async () => {
    answer = () => page([row({ id: 1, source: "note" })]);
    renderPage();
    const box = await screen.findByLabelText("Search memory");
    expect(screen.queryByRole("button", { name: "Clear search" })).toBeNull();
    await userEvent.type(box, "guard");
    await userEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect((box as HTMLInputElement).value).toBe("");
    expect(document.activeElement).toBe(box);
  });

  it("sends the source filter, names it in the count line and Clear filters drops it, focus on the first chip", async () => {
    answer = ({ query }) =>
      query.source === "retain" ? page([row({ id: 9, source: "retain" })]) : page([]);
    renderPage();
    await screen.findByText("No rows");
    expect(screen.queryByRole("button", { name: "Clear filters" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Retained" }));
    await waitFor(() => expect(reads().at(-1)?.query.source).toBe("retain"));
    expect(await screen.findByText("1 row, newest first · Retained")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Last 7 days" }));
    expect(await screen.findByText("1 row, newest first · Retained · last 7 days")).toBeTruthy();
    answer = () => page([]);
    await userEvent.click(screen.getByRole("button", { name: "Retained" }));
    await userEvent.click(await screen.findByRole("button", { name: "Clear filters" }));
    await waitFor(() => expect(reads().at(-1)?.query.source).toBeUndefined());
    expect(filters.at(-1)).toEqual(NO_FILTER);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Tasks" }));
  });

  it("reads the filter it is given and shows the count line's words for it", async () => {
    answer = () => page([row({ id: 9, source: "retain" })], { docs: 5, query: "guard" });
    renderPage({ range: "month", searched: "guard", sources: ["pin", "retain"] });
    expect(await screen.findByDisplayValue("guard")).toBeTruthy();
    expect(
      await screen.findByText("1 hit for “guard” · Pins, Retained · last 30 days"),
    ).toBeTruthy();
    const last = reads().at(-1)?.query;
    expect(last?.q).toBe("guard");
    expect(last?.source).toBe("pin,retain");
    expect(Number(last?.since)).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Retained" }).getAttribute("aria-pressed")).toBe(
      "true",
    );
  });

  it("names the read that is under way, first and again", async () => {
    let release = () => {};
    answer = ({ query }) =>
      query.source === "retain"
        ? new Promise((resolve) => {
            release = () => resolve(page([row({ id: 9, source: "retain" })]));
          })
        : page([row({ id: 1, source: "note" })]);
    renderPage();
    const list = await screen.findByRole("list", { name: "Memory rows" });
    await userEvent.click(screen.getByRole("button", { name: "Retained" }));
    expect(await screen.findByText("Searching…")).toBeTruthy();
    expect(list.getAttribute("aria-busy")).toBe("true");
    release();
    expect(await screen.findByText("1 row, newest first · Retained")).toBeTruthy();
  });

  it("announces a failed read, and keeps Retry in place and busy while it retries", async () => {
    let attempt = 0;
    let release = () => {};
    answer = () => {
      attempt += 1;
      if (attempt === 1) {
        return Response.json({ error: "the memory index is locked" }, { status: 503 });
      }
      return new Promise((resolve) => {
        release = () => resolve(page([row({ id: 1, source: "note" })]));
      });
    };
    renderPage();
    expect(await screen.findByText("Couldn't read memory")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("the memory index is locked");
    const retry = screen.getByRole("button", { name: "Retry" });
    await userEvent.click(retry);
    await waitFor(() => expect(retry.getAttribute("aria-busy")).toBe("true"));
    expect(screen.getByRole("button", { name: "Retry" })).toBe(retry);
    expect(document.activeElement).toBe(retry);
    await userEvent.click(retry);
    expect(reads()).toHaveLength(2);
    release();
    expect(await screen.findByRole("list", { name: "Memory rows" })).toBeTruthy();
  });

  it("deletes a retained row only after the confirmation, once, and announces it", async () => {
    let rowsNow = [row({ id: 2, source: "retain" })];
    answer = () => page(rowsNow);
    let finish = () => {};
    calls = serve({
      "GET /api/memory": (call) => answer(call),
      "POST /api/memory/:id/delete": ({ params }) =>
        new Promise((resolve) => {
          finish = () => {
            rowsNow = [];
            resolve({ id: Number(params.id) });
          };
        }),
    });
    renderPage();
    await userEvent.click(await screen.findByRole("button", { name: "Delete memory row 2" }));
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    const confirm = await screen.findByRole("button", { name: "Delete row" });
    await userEvent.click(confirm);
    await waitFor(() => expect(confirm.getAttribute("aria-disabled")).toBe("true"));
    await userEvent.click(confirm);
    expect(
      calls.filter((c) => c.method === "POST" && c.path.includes("/memory/2/delete")),
    ).toHaveLength(1);
    finish();
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(screen.getByText("Row deleted").getAttribute("role")).toBe("status");
  });

  it("keeps the dialog and says why when the delete fails", async () => {
    answer = () => page([row({ id: 2, source: "retain" })]);
    calls = serve({
      "GET /api/memory": (call) => answer(call),
      "POST /api/memory/:id/delete": () =>
        Response.json({ error: "the row is locked" }, { status: 409 }),
    });
    renderPage();
    await userEvent.click(await screen.findByRole("button", { name: "Delete memory row 2" }));
    await userEvent.click(await screen.findByRole("button", { name: "Delete row" }));
    expect((await screen.findByRole("alert")).textContent).toContain("the row is locked");
    const dialog = screen.getByRole("alertdialog");
    const confirm = screen.getByRole("button", { name: "Delete row" });
    expect(confirm.getAttribute("aria-disabled")).not.toBe("true");
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBe(document.body);
  });

  it("keeps focus inside the dialog while the delete runs", async () => {
    answer = () => page([row({ id: 2, source: "retain" })]);
    calls = serve({
      "GET /api/memory": (call) => answer(call),
      "POST /api/memory/:id/delete": () => new Promise(() => {}),
    });
    renderPage();
    await userEvent.click(await screen.findByRole("button", { name: "Delete memory row 2" }));
    const confirm = await screen.findByRole("button", { name: "Delete row" });
    await userEvent.click(confirm);
    await waitFor(() => expect(confirm.getAttribute("aria-disabled")).toBe("true"));
    expect(document.activeElement).toBe(confirm);
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(screen.getByRole("alertdialog")).toBeTruthy();
  });

  it("leads with a plain sentence while the backend is off, the server's reason behind Details", async () => {
    answer = () =>
      page([], {
        backend: "off",
        reason: "memory.backend is off for this workspace: nothing is indexed",
      });
    renderPage();
    expect(await screen.findByText("Memory is off")).toBeTruthy();
    expect(screen.getByText(/Memory is off\. Turn it on in Settings › Sessions\./)).toBeTruthy();
    expect(screen.queryByText(/nothing is indexed/)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(/nothing is indexed/)).toBeTruthy();
    expect(screen.queryByLabelText("Search memory")).toBeNull();
  });
});
