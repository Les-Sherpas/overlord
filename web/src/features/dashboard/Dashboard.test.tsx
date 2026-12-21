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
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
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

describe("an agent's lens", () => {
  const DEPLOYS = {
    actions: [],
    question: null,
    html: "<p><b>12</b> deploys</p>",
    id: "deploys",
    placement: "dashboard",
    session: null,
    template: null,
    script: {
      error: "exit 2: curl: (6) Could not resolve host",
      every_s: 300,
      reasons: null,
      refreshed_ts: 1_800_000_000,
      review: "accepted",
    },
    set_by: "builder-3",
    set_ts: 1_800_000_000,
    created_ts: 1_800_000_000,
    title: "Deploys this week",
  };

  it("draws its HTML in the lens frame under its title, with what its script is up to", async () => {
    await renderDashboard([], { "GET /api/lenses": () => ({ lenses: [DEPLOYS] }) });
    const card = await screen.findByRole("region", { name: "Deploys this week" });
    const frame = card.querySelector("iframe");
    expect(frame?.getAttribute("title")).toBe("Deploys this week");
    expect(frame?.getAttribute("sandbox")).toBe("allow-scripts");
    expect(card.textContent).toContain("%lens:deploys");
    expect(card.textContent).toContain(
      "Its last refresh failed: exit 2: curl: (6) Could not resolve host",
    );
  });

  it("is removed through the DELETE route once the user confirms", async () => {
    // jsdom has no pointer capture; the head's pointer-up asks for it when the click lands in the head.
    Object.assign(HTMLElement.prototype, { hasPointerCapture: () => false });
    let items = [DEPLOYS];
    const calls = await renderDashboard([], {
      "DELETE /api/lenses/:id": ({ params }) => {
        items = items.filter((i) => i.id !== params.id);
        return { removed: params.id };
      },
      "GET /api/lenses": () => ({ lenses: items }),
    });
    await userEvent.click(await screen.findByRole("button", { name: "Remove Deploys this week" }));
    await userEvent.click(await screen.findByRole("button", { name: "Remove" }));
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Deploys this week" })).toBeNull(),
    );
    expect(calls.filter((c) => c.method === "DELETE")).toEqual([
      {
        body: undefined,
        method: "DELETE",
        path: "/api/lenses/deploys",
        query: { project: "/w" },
      },
    ]);
  });
});
