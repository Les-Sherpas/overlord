import { configureApi } from "@overlord/api/client";
import { type Call, type Routes, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { pluginRoutes } from "@overlord/api/testing/plugins";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
import { webPlatform } from "@/platform";
import { stubMatchMedia } from "@/test/matchMedia";
import { Dashboard } from "./Dashboard";

const NOW = Date.now();
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
const SNAPSHOT = {
  ...fixture,
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s, i) => ({
      ...s,
      closed: i % 2 === 0 ? null : ago(60 * 24 * i + 30),
      created: ago(60 * 24 * (i + 1)),
    })),
  },
};

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

afterEach(() => {
  vi.unstubAllGlobals();
});

async function renderDashboard(stored: unknown[], routes: Routes = {}): Promise<Call[]> {
  let layout = { cards: stored };
  const calls = serve({
    ...routes,
    ...pluginRoutes({ overlord_version: "10.1.0", plugins: [], plugins_enabled: true }),
    "GET /api/dashboard/layout": () => layout,
    "GET /api/snapshot": () => SNAPSHOT,
    "PUT /api/dashboard/layout": ({ body }) => {
      layout = body as typeof layout;
      return layout;
    },
  });
  const root = createRootRoute({
    component: () => (
      <DockProvider main={null} project="/w" workspace="w">
        <Dashboard />
      </DockProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  await router.load();
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return calls;
}

const placement = (section: HTMLElement) => {
  const wrapper = section.parentElement as HTMLElement;
  return { column: wrapper.style.gridColumn, row: wrapper.style.gridRow };
};

describe("the dashboard grid", () => {
  it("moves a card one cell with an arrow key, resizes it with shift, and stores each change", async () => {
    const calls = await renderDashboard([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = grip.closest("section") as HTMLElement;
    expect(placement(card)).toEqual({ column: "1 / span 1", row: "1 / span 2" });
    grip.focus();

    await userEvent.keyboard("{ArrowRight}");
    await waitFor(() => expect(placement(card).column).toBe("2 / span 1"));
    await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
    await waitFor(() => expect(placement(card).row).toBe("1 / span 3"));

    const puts = calls.filter((c) => c.method === "PUT");
    expect(puts).toHaveLength(2);
    expect(puts[1]?.body).toMatchObject({
      cards: expect.arrayContaining([{ col: 1, h: 3, ref: "tasks", row: 0, w: 1 }]),
    });
    expect(screen.getByRole("status").textContent).toBe("column 2, row 1, 1 by 3 cells");
    expect(document.activeElement).toBe(grip);
  });

  it("draws a stored layout, and repairs one whose cards overlap", async () => {
    await renderDashboard([
      { col: 0, h: 2, ref: "tasks", row: 0, w: 2 },
      { col: 1, h: 2, ref: "week", row: 1, w: 1 },
    ]);
    const tasks = (await screen.findByRole("region", { name: "Tasks" })) as HTMLElement;
    const week = screen.getByRole("region", { name: "This week" });
    expect(placement(tasks)).toEqual({ column: "1 / span 2", row: "1 / span 2" });
    expect(placement(week)).not.toEqual({ column: "2 / span 1", row: "2 / span 2" });
  });

  it("keeps two columns and the drag grips in a narrow docked column, whatever the width or text size", async () => {
    stubMatchMedia(false);
    document.documentElement.style.fontSize = "18.4px";
    await renderDashboard([]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    expect(placement(grip.closest("section") as HTMLElement)).toEqual({
      column: "1 / span 2",
      row: "1 / span 2",
    });
    document.documentElement.style.fontSize = "";
  });

  it("is one column in the phone sheet, in the stored order, with nothing to drag", async () => {
    stubMatchMedia(true);
    await renderDashboard([
      { col: 1, h: 2, ref: "week", row: 0, w: 1 },
      { col: 0, h: 2, ref: "tasks", row: 0, w: 1 },
    ]);
    const tasks = (await screen.findByRole("region", { name: "Tasks" })) as HTMLElement;
    expect(screen.queryByRole("button", { name: /^Move or resize/u })).toBeNull();
    expect(placement(tasks)).toEqual({ column: "1", row: "auto / span 2" });
    const order = screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"));
    expect(order.indexOf("Tasks")).toBeLessThan(order.indexOf("This week"));
  });
});
