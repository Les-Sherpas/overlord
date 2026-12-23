import type * as AuthModule from "@overlord/api/auth";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import atlas from "@overlord/api/testing/fixtures/task-atlas.json";
import { QueryClient, QueryClientProvider, queryOptions } from "@tanstack/react-query";
import { createMemoryHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ComponentProps, ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { writeMode } from "@/features/sessions/graph/graphStore";
import type * as AtlasModule from "@/features/sessions/graph/TaskAtlas";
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

const atlasFailure = vi.hoisted(() => ({ active: false }));
vi.mock("@/features/sessions/graph/TaskAtlas", async (original) => {
  const { default: TaskAtlas } = await original<typeof AtlasModule>();
  return {
    default: (props: ComponentProps<typeof TaskAtlas>) => {
      if (atlasFailure.active) throw new Error("Atlas rendering failed");
      return <TaskAtlas {...props} />;
    },
  };
});

const PROJECT = atlas.shared.workspace;
const TASKS = `/tasks?${new URLSearchParams({ project: PROJECT })}`;

function fixtureReads(
  graph: boolean | undefined,
  reply: () => unknown,
  subjects = fixture.table.subjects,
) {
  return serve({
    "GET /api/snapshot": () => ({
      ...fixture,
      sections: graph === undefined ? fixture.sections : { ...fixture.sections, graph },
      table: { ...fixture.table, subjects },
    }),
    "GET /api/tickets/:slug/history": () => ({ entries: [], next_before: null }),
    "GET /api/tasks/atlas": ({ query }) => {
      expect(query.project).toBe(PROJECT);
      return reply();
    },
    "GET /api/workspaces": () => [{ key: PROJECT, name: "Test" }],
  });
}

beforeEach(() => {
  fixtureReads(true, () => atlas.shared);
});
afterEach(() => {
  atlasFailure.active = false;
  vi.restoreAllMocks();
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
      <TooltipProvider delay={0}>
        <RouterProvider router={router} />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  return router;
}

describe("the Tasks view", () => {
  it("restores an explicit Table link even when the browser prefers Graph", async () => {
    const router = await openAt(TASKS);
    expect(await screen.findByRole("heading", { name: "Dependency Atlas" })).toBeTruthy();
    await screen.findByText("3 tasks · 2 blockages");
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    await screen.findByRole("table", { name: "Tasks" });
    const link = router.state.location.href;
    cleanup();

    writeMode(PROJECT, "graph");
    await openAt(link);
    expect(await screen.findByRole("table", { name: "Tasks" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Dependency Atlas" })).toBeNull();
  });

  it("only offers table search in Table and keeps it when switching back", async () => {
    await openAt(`${TASKS}&view=table&q=login`);
    expect((await screen.findByRole<HTMLInputElement>("textbox", { name: "Search" })).value).toBe(
      "login",
    );
    fireEvent.click(screen.getByRole("button", { name: "Atlas" }));
    expect(await screen.findByRole("heading", { name: "Dependency Atlas" })).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Search" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    expect((await screen.findByRole<HTMLInputElement>("textbox", { name: "Search" })).value).toBe(
      "login",
    );
  });

  it.each([
    [288, false],
    [343, false],
    [520, false],
    [960, true],
  ] as const)("fits both view controls at %i px of page width", async (width, inHeader) => {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 0, width, 40),
    );
    await openAt(`${TASKS}&view=table&q=login`);
    const search = await screen.findByRole("textbox", { name: "Search" });
    const toggle = screen.getByRole("button", { name: "Atlas" });
    const header = screen.getByRole("heading", { name: "Tasks" }).closest("header");
    expect(header?.contains(search)).toBe(inHeader);
    expect(header?.contains(toggle)).toBe(inHeader);
  });

  it("can open Table and keep an open task when Atlas crashes", async () => {
    atlasFailure.active = true;
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    await openAt(`${TASKS}&view=graph&task=fix-login`);
    await screen.findByText("Dependency Atlas could not be displayed", {
      selector: "[role=alert]",
    });
    await screen.findByRole("region", { name: "Fix the login redirect" });
    fireEvent.click(screen.getByRole("button", { name: "Open Table" }));
    await screen.findByRole("table", { name: "Tasks" });
    expect(screen.getByRole("region", { name: "Fix the login redirect" })).toBeTruthy();
  });

  it.each(["invoker", "search", "heading"] as const)(
    "restores focus to the %s after closing the evidence owner's panel",
    async (destination) => {
      const blockage = atlas.shared.blockages.find((one) => one.case === "catalog_pr_merged");
      if (!blockage) throw new Error("Missing synthetic merge milestone");
      fixtureReads(
        true,
        () => atlas.shared,
        fixture.table.subjects.map((one) =>
          one.slug === "fix-login" ? { ...one, slug: "a" } : one,
        ),
      );
      const router = await openAt(`${TASKS}&view=graph&trace=blockage:${blockage.blockage_key}`);
      const owners = await screen.findAllByRole("link", {
        name: "PR owner: Fix the login redirect",
      });
      expect(owners).toHaveLength(2);
      const opener = owners[1];
      if (!opener) throw new Error("Missing second owner link");
      await userEvent.click(opener);
      const panel = await screen.findByRole("region", { name: "Fix the login redirect" });
      expect(document.activeElement).toBe(panel);
      if (destination !== "invoker") {
        await act(() =>
          router.navigate({
            replace: true,
            search: {
              project: PROJECT,
              task: "a",
              view: destination === "search" ? "graph" : "table",
            },
            to: "/tasks",
          }),
        );
        expect(opener.isConnected).toBe(false);
      }
      const target =
        destination === "search"
          ? screen.getByRole("textbox", { name: /Find a /u })
          : destination === "heading"
            ? screen.getByRole("heading", { name: "Tasks" })
            : opener;
      fireEvent.keyDown(panel, { key: "Escape" });
      await waitFor(() => expect(document.activeElement).toBe(target));
    },
  );

  it.each([undefined, false])(
    "preserves plain Table without fetching Atlas when graph is %s",
    async (graph) => {
      const calls = fixtureReads(graph, () => atlas.shared);
      await openAt(`${TASKS}&view=graph`);
      await screen.findByRole("table", { name: "Tasks" });
      expect(screen.queryByRole("button", { name: "Atlas" })).toBeNull();
      expect(calls.some(({ path }) => path === "/api/tasks/atlas")).toBe(false);
    },
  );

  it("keeps an opaque blockage trace and both independent binding records when switching to Table", async () => {
    const blockage = atlas.shared.blockages.find((one) => one.case === "catalog_pr_merged");
    if (!blockage) throw new Error("Missing synthetic merge milestone");
    const router = await openAt(`${TASKS}&trace=blockage:${blockage.blockage_key}`);
    await screen.findByRole("heading", { name: "Trace evidence: Pull request merged" });
    expect(screen.getByText("Direct waiting tasks · 2")).toBeTruthy();
    expect(screen.getByText("Further downstream · 1")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Table" }));
    await screen.findByRole("table", { name: "Tasks" });
    expect(
      screen.getByRole("heading", { name: "Trace evidence: Pull request merged" }),
    ).toBeTruthy();
    expect(
      screen
        .getAllByText(/B24[12]/u)
        .map((text) => text.textContent)
        .sort(),
    ).toEqual(["B241", "B242"]);
    expect(router.state.location.search.trace).toBe(`blockage:${blockage.blockage_key}`);
  });

  it.each([
    [{ ...atlas.over_limit, workspace: PROJECT }, "Workspace exceeds the Atlas limit"],
    [503, "Dependency Atlas unavailable"],
    [{ ...atlas.shared, workspace: "/test/not-current" }, "Dependency Atlas unavailable"],
  ] as const)(
    "separates over-limit, unavailable and wrong-scope reads (%#)",
    async (reply, message) => {
      fixtureReads(true, () =>
        reply === 503 ? Response.json({ error: "unavailable" }, { status: 503 }) : reply,
      );
      await openAt(TASKS);
      await screen.findByText(message);
      expect(screen.queryByRole("group", { name: "Dependency map" })).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Table" }));
      await screen.findByRole("table", { name: "Tasks" });
    },
  );
});
