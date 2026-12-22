import { zTodos } from "@overlord/api/client/zod.gen";
import { notFound, type Routes, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { todosPage } from "@overlord/api/testing/todos";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";
import { stubPaneWidth } from "@/test/paneWidth";

const PROJECT = "/test/workspace";
const ROWS = zTodos.parse(fixture.todos);

afterEach(() => vi.restoreAllMocks());

function serveMessages(routes: Routes = {}) {
  stubPaneWidth(1400);
  return serve({
    "GET /api/agent-counts": notFound,
    "GET /api/artifacts": () => [],
    "GET /api/auth/me": () => ({ csrf: "test", subject: "owner@example.test" }),
    "GET /api/processes": notFound,
    "GET /api/sessions": () => [],
    "GET /api/settings": notFound,
    "GET /api/snapshot": () => fixture,
    "GET /api/todos": ({ query }) => todosPage(ROWS, query),
    "GET /api/upgrade": notFound,
    "GET /api/usage/status": notFound,
    "GET /api/workspaces": () => [{ key: PROJECT, name: "Test" }],
    ...routes,
  });
}

async function openMessages() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const router = createRouter({
    context: { queryClient },
    history: createMemoryHistory({
      initialEntries: [`/messages?project=${encodeURIComponent(PROJECT)}`],
    }),
    routeTree,
  });
  await router.load();
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return router;
}

it("preserves the current search when closing a panel opened before the search changed", async () => {
  serveMessages();
  const router = await openMessages();
  const link = await screen.findByRole("link", { name: /^Answer billing thread/u });
  await userEvent.click(link);
  await screen.findByRole("region", { name: "Answer billing thread" });
  await act(() =>
    router.navigate({
      replace: true,
      search: (prev) => ({ ...prev, q: "billing" }),
      to: "/messages",
    }),
  );
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(router.state.location.search).not.toHaveProperty("todo"));
  expect(router.state.location.search).toMatchObject({ q: "billing" });

  const listIndex = router.history.location.state.__TSR_index;
  await userEvent.click(screen.getByRole("link", { name: /^Answer billing thread/u }));
  await screen.findByRole("region", { name: "Answer billing thread" });
  expect(router.history.location.state.__TSR_index).toBe(listIndex + 1);
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(router.history.location.state.__TSR_index).toBe(listIndex));
});

it.each([
  { input: { q: "billing" }, name: "search", wire: { key: "q", value: "billing" } },
  { input: { f: "band:needs" }, name: "filter", wire: { key: "band", value: "needs" } },
  { input: { sort: "state" }, name: "sort", wire: { key: "sort", value: "state" } },
])("blocks bulk writes from placeholder rows after a $name change", async ({ input, wire }) => {
  let release: () => void = () => undefined;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  const page = { ...todosPage(ROWS.slice(0, 2)), total: 3 };
  const calls = serveMessages({
    "GET /api/todos": async ({ query }) => {
      if (query[wire.key] === wire.value) await ready;
      return page;
    },
    "GET /api/todos/ids": () => [],
    "POST /api/todos/bulk": () => ({ results: [] }),
  });
  try {
    const router = await openMessages();
    const table = await screen.findByRole("table", { name: "Messages" });
    await userEvent.click(within(table).getByRole("checkbox", { name: "Select all" }));
    const bar = await screen.findByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "Select all 3 todos" }));
    expect(bar.textContent).toContain("All 3 selected");
    await act(() =>
      router.navigate({
        replace: true,
        search: (prev) => ({ ...prev, ...input }),
        to: "/messages",
      }),
    );
    await waitFor(() => expect(table.closest("[aria-busy=true]")).not.toBeNull());
    expect(
      within(table).getByRole("checkbox", { name: "Select all" }).getAttribute("aria-disabled"),
    ).toBe("true");
    await waitFor(() => expect(screen.queryByRole("toolbar", { name: "Selection" })).toBeNull());
    release();
    await waitFor(() => expect(table.closest("[aria-busy=true]")).toBeNull());
    await userEvent.click(within(table).getByRole("checkbox", { name: "Select all" }));
    const next = await screen.findByRole("toolbar", { name: "Selection" });
    expect(within(next).getByRole("button", { name: "Select all 3 todos" })).toBeTruthy();
    expect(calls.some((c) => c.path === "/api/todos/ids" || c.method === "POST")).toBe(false);
  } finally {
    release();
  }
});
