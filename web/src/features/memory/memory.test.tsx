import type { MemoryRow, MemoryPage as Page } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { MemoryPage } from "./MemoryPage";

vi.mock("@tanstack/react-router", () => ({
  Link: ({ children, search }: { children: unknown; search: { task: string } }) => (
    <a href={`/tasks?task=${search.task}`}>{children as string}</a>
  ),
}));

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

function renderPage() {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <SidebarProvider>
        <MemoryPage hrefOf={() => "#"} open={vi.fn()} project={PROJECT} vocab={{}} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

const reads = () => calls.filter((c) => c.method === "GET");

describe("MemoryPage", () => {
  it("lists rows and keeps derived ones with their reason", async () => {
    answer = () =>
      page([
        row({ id: 2, source: "retain" }),
        row({ id: 1, source: "note", subject: "fix-merge" }),
      ]);
    renderPage();
    const list = await screen.findByRole("list", { name: "Memory rows" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByText(/Only retained rows can be deleted/)).toBeTruthy();
    expect(within(list).getByRole("link", { name: "fix-merge" }).getAttribute("href")).toBe(
      "/tasks?task=fix-merge",
    );
    expect(within(list).getAllByRole("button", { name: /Delete memory row/ })).toHaveLength(1);
  });

  it("searches on submit and shows each hit's rank and scores", async () => {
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
    expect(await screen.findByText(/keyword #1 \(bm25 -2.50\) · meaning #2/)).toBeTruthy();
    expect(screen.getByText(/meaning skipped: memory.embedder is off/)).toBeTruthy();
    expect(reads().at(-1)?.query.q).toBe("guard");
  });

  it("sends the source filter", async () => {
    answer = () => page([]);
    renderPage();
    await screen.findByText("No rows");
    await userEvent.click(screen.getByRole("button", { name: "Retained" }));
    await waitFor(() => expect(reads().at(-1)?.query.source).toBe("retain"));
  });

  it("deletes a retained row only after the confirmation", async () => {
    answer = () => page([row({ id: 2, source: "retain" })]);
    renderPage();
    await userEvent.click(await screen.findByRole("button", { name: "Delete memory row 2" }));
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    await userEvent.click(await screen.findByRole("button", { name: "Delete row" }));
    await waitFor(() =>
      expect(calls.some((c) => c.method === "POST" && c.path.includes("/memory/2/delete"))).toBe(
        true,
      ),
    );
  });

  it("says why there is nothing to list while the backend is off", async () => {
    answer = () =>
      page([], {
        backend: "off",
        reason: "memory.backend is off for this workspace: nothing is indexed",
      });
    renderPage();
    expect(await screen.findByText("Memory is off")).toBeTruthy();
    expect(screen.getByText(/nothing is indexed/)).toBeTruthy();
    expect(screen.queryByLabelText("Search memory")).toBeNull();
  });
});
