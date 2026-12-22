import type * as AuthModule from "@overlord/api/auth";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider, queryOptions } from "@tanstack/react-query";
import { createMemoryHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { writeMode } from "@/features/sessions/graph/graphStore";
import { routeTree } from "@/routeTree.gen";

vi.mock("@overlord/api/auth", async (original) => ({
  ...(await original<typeof AuthModule>()),
  meQuery: queryOptions({
    queryFn: () => ({ csrf: "c", subject: "owner" }),
    queryKey: ["me-stub"],
    retry: false,
  }),
}));

vi.mock("@/features/shell/Shell", () => ({
  Shell: ({ children }: { readonly children: ReactNode }) => children,
}));

const PROJECT = "/test/tasks-view";
const TASKS = `/tasks?${new URLSearchParams({ project: PROJECT })}`;

beforeEach(() => {
  serve({
    "GET /api/snapshot": () => ({ ...fixture, sections: { ...fixture.sections, graph: true } }),
    "GET /api/workspaces": () => [{ key: PROJECT, name: "Test" }],
  });
});

async function openAt(path: string) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const router = createRouter({
    context: { queryClient },
    history: createMemoryHistory({ initialEntries: [path] }),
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

describe("the Tasks view", () => {
  it("restores an explicit Table link even when the browser prefers Graph", async () => {
    writeMode(PROJECT, "graph");
    const router = await openAt(TASKS);
    expect(await screen.findByLabelText("Graph of 3 open tasks")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    await screen.findByRole("table", { name: "Tasks" });
    const link = router.state.location.href;
    cleanup();

    writeMode(PROJECT, "graph");
    await openAt(link);
    expect(await screen.findByRole("table", { name: "Tasks" })).toBeTruthy();
    expect(screen.queryByLabelText(/^Graph of/u)).toBeNull();
  });

  it("only offers table search in Table and keeps it when switching back", async () => {
    await openAt(`${TASKS}&view=table&q=login`);
    expect((await screen.findByRole<HTMLInputElement>("textbox", { name: "Search" })).value).toBe(
      "login",
    );
    fireEvent.click(screen.getByRole("button", { name: "Graph" }));
    expect(await screen.findByLabelText("Graph of 3 open tasks")).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Search" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    expect((await screen.findByRole<HTMLInputElement>("textbox", { name: "Search" })).value).toBe(
      "login",
    );
  });
});
