import type * as AuthModule from "@overlord/api/auth";
import type { MemoryPage } from "@overlord/api/client/types.gen";
import { type Handler, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import snapshot from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider, queryOptions } from "@tanstack/react-query";
import { createMemoryHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";

vi.mock("@overlord/api/auth", async (original) => ({
  ...(await original<typeof AuthModule>()),
  meQuery: queryOptions({
    queryFn: () => ({ csrf: "c", subject: "owner" }),
    queryKey: ["me-stub"],
  }),
}));

const PROJECT = "/test/workspace";
const EMPTY = {
  backend: "local",
  docs: 0,
  query: "",
  reason: null,
  rerank: null,
  rows: [],
  total: 0,
  vector: null,
} satisfies MemoryPage;

async function openMemory(read: Handler = () => EMPTY) {
  const calls = serve({
    "GET /api/agent-counts": notFound,
    "GET /api/artifacts": () => [],
    "GET /api/memory": read,
    "GET /api/processes": notFound,
    "GET /api/sessions": () => [],
    "GET /api/settings": notFound,
    "GET /api/snapshot": () => ({ ...snapshot, sections: { ...snapshot.sections, todos: false } }),
    "GET /api/upgrade": notFound,
    "GET /api/usage/status": notFound,
    "GET /api/workspaces": () => [{ key: PROJECT, name: "Test" }],
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const history = createMemoryHistory({
    initialEntries: [`/memory?project=${encodeURIComponent(PROJECT)}`],
  });
  const router = createRouter({ context: { queryClient }, history, routeTree });
  await router.load();
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await screen.findByText("Memory holds no row yet.");
  return { calls, history, router };
}

it("does not report an empty result from a previous URL while the submitted search is pending", async () => {
  let finishSearch: ((response: Response) => void) | undefined;
  const search = new Promise<Response>((resolve) => {
    finishSearch = resolve;
  });
  const { calls } = await openMemory(({ query }) => (query.q === "guard" ? search : EMPTY));
  const user = userEvent.setup();
  await user.type(screen.getByRole("searchbox", { name: "Search memory" }), "guard{Enter}");
  await waitFor(() => expect(calls.some(({ query }) => query.q === "guard")).toBe(true));
  expect(await screen.findByText("Searching…")).toBeTruthy();
  expect(screen.queryByText("No rows", { exact: true })).toBeNull();

  await act(() => finishSearch?.(Response.json({ ...EMPTY, query: "guard" })));
  expect(await screen.findByText("Nothing in memory matches this search.")).toBeTruthy();
});

it("reveals restored filters at both ends of a narrow chip rail on Back and Forward", async () => {
  const { history, router } = await openMemory();
  const early = screen.getByRole("button", { name: "Retained" });
  const late = screen.getByRole("button", { name: "Last 30 days" });
  const rail = early.parentElement?.parentElement;
  if (rail === null || rail === undefined) {
    throw new Error("Missing Memory filter rail");
  }
  Object.defineProperties(rail, { clientWidth: { value: 320 }, scrollWidth: { value: 540 } });
  vi.spyOn(rail, "getBoundingClientRect").mockImplementation(() => new DOMRect(0, 0, 320, 40));
  vi.spyOn(early, "getBoundingClientRect").mockImplementation(
    () => new DOMRect(16 - rail.scrollLeft, 0, 65, 36),
  );
  vi.spyOn(late, "getBoundingClientRect").mockImplementation(
    () => new DOMRect(417 - rail.scrollLeft, 0, 75, 36),
  );

  await act(() =>
    router.navigate({ search: { project: PROJECT, source: "retain" }, to: "/memory" }),
  );
  await act(() => router.navigate({ search: { project: PROJECT, range: "month" }, to: "/memory" }));
  await waitFor(() => expect(late.getBoundingClientRect().right).toBeLessThan(320));

  await act(() => history.back());
  await waitFor(() => {
    expect(early.getAttribute("aria-pressed")).toBe("true");
    expect(early.getBoundingClientRect().left).toBeGreaterThanOrEqual(0);
  });

  await act(() => history.forward());
  await waitFor(() => {
    expect(late.getAttribute("aria-pressed")).toBe("true");
    expect(late.getBoundingClientRect().right).toBeLessThan(320);
  });
});
