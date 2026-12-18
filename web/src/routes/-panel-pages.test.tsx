/**
 * The Roles & jobs and Schedules pages are real destinations: their links open them, and a view in the URL (a search,
 * a filter, no grouping) is the view they draw. Through the real route tree in a memory router, as `-home.test.tsx`
 * does. The `-` prefix keeps this file out of the route tree.
 */

import type * as AuthModule from "@overlord/api/auth";
import { zTodos } from "@overlord/api/client/zod.gen";
import { notFound, serve, takeUnmatched } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { schedulesList } from "@overlord/api/testing/schedules";
import { todosPage } from "@overlord/api/testing/todos";
import { QueryClient, QueryClientProvider, queryOptions } from "@tanstack/react-query";
import {
  type AnyRouter,
  createMemoryHistory,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";
import { FakeEventSource } from "@/test/fakeEventSource";
import { stubPaneWidth } from "@/test/paneWidth";

vi.mock("@overlord/api/auth", async (original) => {
  const real = await original<typeof AuthModule>();
  return {
    ...real,
    meQuery: queryOptions({
      queryFn: () => ({ csrf: "c", subject: "owner" }),
      queryKey: ["me-stub"],
      retry: false,
    }),
  };
});

const PROJECT = "/test/workspace";
const axis = {
  sessions: 0,
  builds: 0,
  left: 9000,
  measured: null,
  other: 0,
  reserve: 1000,
  total: 10_000,
};

afterEach(() => vi.restoreAllMocks());

/** The workspace overlordd answers for, in a frame wide enough for the dock as a column, where the selected task's panel shows. */
function serveWorkspace(todos: "on" | "vigie off" | "hidden" = "on") {
  const todosOn = todos === "on";
  stubPaneWidth(1400);
  return serve({
    "GET /api/artifacts": () => [],
    "GET /api/sessions/:id/status": notFound,
    "GET /api/sessions": () => [
      {
        main: true,
        profile: "lead",
        session: "Ada",
        running: true,
        ticket: null,
        working: true,
        pid: null,
      },
      {
        main: false,
        profile: "worker",
        session: "w1",
        running: true,
        ticket: "B",
        working: false,
        pid: null,
      },
    ],
    "GET /api/processes": () => ({
      sessions: 1,
      cpu: axis,
      enabled: true,
      entries: [],
      held: null,
      ram: axis,
      source: "declared",
    }),
    "GET /api/schedules": () => schedulesList([]),
    "GET /api/settings": notFound,
    "GET /api/snapshot": () =>
      todosOn
        ? fixture
        : {
            ...fixture,
            sections: { ...fixture.sections, todos: false },
            vigie: todos === "hidden",
          },
    // Vigie off: no route for the todos, so any read of them fails the test.
    ...(todosOn ? { "GET /api/todos": () => todosPage(zTodos.parse(fixture.todos)) } : {}),
    "GET /api/upgrade": notFound,
    "GET /api/usage/status": notFound,
    "GET /api/agent-counts": notFound,
    "GET /api/workspaces": () => [{ key: PROJECT, name: "Test" }],
  });
}

beforeEach(() => void serveWorkspace());

/** The router once it settled on `path`, its page drawn. */
async function openAt(path: string): Promise<AnyRouter> {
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

// The pages load their lazy modules on first render, which a coverage run under load takes longer than a test's
// 5s. Draw each page the tests open once here, so the tests time what they exercise.
beforeAll(async () => {
  vi.stubGlobal("EventSource", FakeEventSource);
  serveWorkspace();
  await openAt(href("/roles"));
  await screen.findByRole("table", { name: "Roles & jobs" });
  cleanup();
  await openAt(href("/schedules"));
  await screen.findByRole("table", { name: "Schedules" });
  cleanup();
  await openAt(`${href("/tasks")}&task=fix-login`);
  await screen.findByRole("region", { name: "Fix the login redirect" });
  cleanup();
  vi.unstubAllGlobals();
  takeUnmatched();
}, 60_000);

const href = (path: string): string =>
  `${path}?${new URLSearchParams({ project: PROJECT }).toString()}`;

describe("the pages the rail's last two items open", () => {
  it("opens Roles & jobs on its link, its rows grouped by kind", async () => {
    await openAt(href("/roles"));
    const heading = await screen.findByRole("heading", { level: 1, name: "Roles & jobs" });
    expect(heading).toBeTruthy();
    const table = await screen.findByRole("table", { name: "Roles & jobs" });
    expect(within(table).getByRole("button", { name: /^Scout\s*1$/u })).toBeTruthy();
  });

  it("opens Schedules on its link, every cron row in it", async () => {
    await openAt(href("/schedules"));
    expect(await screen.findByRole("heading", { level: 1, name: "Schedules" })).toBeTruthy();
    const table = await screen.findByRole("table", { name: "Schedules" });
    expect(within(table).getByText("scout-scan:slack")).toBeTruthy();
    expect(within(table).getByRole("button", { name: /^System\s*1$/u })).toBeTruthy();
  });

  it("draws the view its URL names: a search, and no grouping", async () => {
    await openAt(`${href("/schedules")}&q=slack&group=none`);
    const table = await screen.findByRole("table", { name: "Schedules" });
    expect(within(table).queryByRole("button", { name: /^System\s/u })).toBeNull();
    expect(within(table).getByText("scout-scan:slack")).toBeTruthy();
    await waitFor(() =>
      expect((screen.getByRole("textbox", { name: "Search" }) as HTMLInputElement).value).toBe(
        "slack",
      ),
    );
  });

  it("keeps a search that matches nothing on the page, saying nothing matches and how to clear it", async () => {
    await openAt(`${href("/roles")}&q=nothing-matches-this`);
    expect(await screen.findByText("No roles & jobs match “nothing-matches-this”")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Roles & jobs" })).toBeNull();
    expect(screen.queryByText("slack")).toBeNull();
    expect(screen.getByRole("button", { name: "Clear filters" })).toBeTruthy();
  });
});

describe("a task's panel in the URL", () => {
  it("opens from ?task=, draws its status chip, and Escape closes it", async () => {
    await openAt(`${href("/tasks")}&task=fix-login`);
    const panel = await screen.findByRole("region", { name: "Fix the login redirect" });
    expect(panel.querySelector("[data-slot=task-status]")?.getAttribute("data-status")).toBe(
      "working",
    );
    expect(within(panel).getByText("42%")).toBeTruthy();
    expect(within(panel).getByRole("link", { name: "Open chat with Ann" })).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Fix the login redirect" })).toBeNull(),
    );
  });

  it("goes on from an old Sessions link with ?ticket= to the Tasks page with that task's panel", async () => {
    const router = await openAt(`${href("/sessions")}&ticket=fix-login`);
    expect(router.state.location.pathname).toBe("/tasks");
    expect(router.state.location.search).toMatchObject({ task: "fix-login" });
    expect(await screen.findByRole("region", { name: "Fix the login redirect" })).toBeTruthy();
  });
});

describe("the Messages page while Vigie is off", () => {
  it("reads no todo, draws no list, and links to where Vigie is turned on", async () => {
    const calls = serveWorkspace("vigie off");
    await openAt(href("/messages"));
    expect(await screen.findByRole("heading", { level: 1, name: "Messages" })).toBeTruthy();
    expect(await screen.findByText("The todos are off")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Messages" })).toBeNull();
    expect(screen.queryByRole("button", { name: "New todo…" })).toBeNull();
    expect(screen.getByText("Vigie holds the todos, and it is switched off.")).toBeTruthy();
    const link = screen.getByRole("link", { name: "Turn on in Settings" });
    expect(link.getAttribute("href")).toContain("section=integrations");
    expect(calls.map((c) => c.path)).not.toContain("/api/todos");
    // The rail keeps its Messages item: only the page and the count go quiet.
    expect(
      within(screen.getByRole("navigation", { name: "Primary" })).getByRole("link", {
        name: /^Messages$/u,
      }),
    ).toBeTruthy();
  });

  it("points to the Panel settings, not Vigie, when Vigie is on and the workspace hides the todos", async () => {
    serveWorkspace("hidden");
    await openAt(href("/messages"));
    expect(await screen.findByText("The todos are off")).toBeTruthy();
    expect(screen.getByText("The todos are hidden in the Panel settings.")).toBeTruthy();
    const link = screen.getByRole("link", { name: "Turn on in Settings" });
    expect(link.getAttribute("href")).toContain("section=panel");
  });
});
