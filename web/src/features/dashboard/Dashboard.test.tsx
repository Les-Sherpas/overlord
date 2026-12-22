import { configureApi } from "@overlord/api/client";
import { client as apiClient } from "@overlord/api/client/client.gen";
import { type DashboardLayout, dashboardLayoutQuery } from "@overlord/api/dashboard/layout";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Routes, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { pluginRoutes } from "@overlord/api/testing/plugins";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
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

async function renderDashboard(stored: DashboardLayout["cards"], routes: Routes = {}) {
  let layout = { cards: stored };
  const calls = serve({
    ...pluginRoutes({ overlord_version: "10.1.0", plugins: [], plugins_enabled: true }),
    "GET /api/dashboard/layout": () => layout,
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
    "GET /api/snapshot": () => SNAPSHOT,
    "PUT /api/dashboard/layout": ({ body }) => {
      layout = body as typeof layout;
      return layout;
    },
    ...routes,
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
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return { calls, client };
}

/** A response the test server holds until the test chooses to finish it. */
function responseGate() {
  // The web project's ES2023 library predates Promise.withResolvers.
  let open = () => {};
  const wait = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { open, wait };
}

function dashboardPointer(card: HTMLElement) {
  const head = card.querySelector(".ov-card-head");
  const grid = card.parentElement?.parentElement;
  if (!(head instanceof HTMLElement) || !(grid instanceof HTMLElement)) {
    throw new Error("Missing dashboard drag surface");
  }
  Object.defineProperty(grid, "clientWidth", { configurable: true, value: 408 });
  // jsdom does not implement pointer capture. Dispatch move/end on the capture target.
  const captures = new Set<number>();
  Object.assign(grid, {
    hasPointerCapture: (id: number) => captures.has(id),
    releasePointerCapture: (id: number) => captures.delete(id),
    setPointerCapture: (id: number) => captures.add(id),
  });
  return { grid, head };
}

const NO_OPEN_TASKS = {
  ...SNAPSHOT,
  table: {
    ...SNAPSHOT.table,
    subjects: SNAPSHOT.table.subjects.map((subject) => ({ ...subject, closed: ago(30) })),
  },
};

const placement = (section: HTMLElement) => {
  const wrapper = section.parentElement as HTMLElement;
  return { column: wrapper.style.gridColumn, row: wrapper.style.gridRow };
};

describe("the dashboard grid", () => {
  it("moves a card one cell with an arrow key, resizes it with shift, and stores each change", async () => {
    const { calls } = await renderDashboard([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = grip.closest("section") as HTMLElement;
    expect(placement(card)).toEqual({ column: "1 / span 1", row: "1 / span 2" });
    grip.focus();

    await userEvent.keyboard("{ArrowRight}");
    await waitFor(() => expect(placement(card).column).toBe("2 / span 1"));
    await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
    await waitFor(() => expect(placement(card).row).toBe("1 / span 3"));

    await waitFor(() => expect(calls.filter((c) => c.method === "PUT")).toHaveLength(2));
    const puts = calls.filter((c) => c.method === "PUT");
    expect(puts[1]?.body).toMatchObject({
      cards: expect.arrayContaining([{ col: 1, h: 3, ref: "tasks", row: 0, w: 1 }]),
    });
    expect(screen.getByRole("status").textContent).toBe("column 2, row 1, 1 by 3 cells");
    expect(document.activeElement).toBe(grip);
  });

  it("composes successive keys even before React has rendered the first move", async () => {
    const { calls } = await renderDashboard([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = await screen.findByRole("region", { name: "Tasks" });
    act(() => {
      fireEvent.keyDown(grip, { key: "ArrowDown" });
      fireEvent.keyDown(grip, { key: "ArrowDown" });
    });
    await waitFor(() => expect(calls.filter((call) => call.method === "PUT")).toHaveLength(2));
    expect(calls.filter((call) => call.method === "PUT").at(-1)?.body).toMatchObject({
      cards: expect.arrayContaining([{ col: 0, h: 2, ref: "tasks", row: 2, w: 1 }]),
    });
    expect(placement(card).row).toBe("3 / span 2");
  });

  it("preserves a hidden card's cell even when a visible reorder would push another card into it", async () => {
    const tasks = { col: 0, h: 3, ref: "tasks", row: 2, w: 2 };
    let snapshot: typeof SNAPSHOT = NO_OPEN_TASKS;
    const { calls, client } = await renderDashboard(
      [
        tasks,
        { col: 0, h: 1, ref: "week", row: 0, w: 1 },
        { col: 0, h: 1, ref: "chantiers", row: 1, w: 1 },
      ],
      {
        "GET /api/chantiers": () => ({
          chantiers: [],
          configured: true,
          default_section: "To do",
          done: [],
          titles: [],
          week_start: "monday",
        }),
        "GET /api/snapshot": () => snapshot,
      },
    );
    const chantiers = await screen.findByRole("region", { name: "Chantiers" });
    const grip = await screen.findByRole("button", { name: /^Move or resize This week/u });
    const week = screen.getByRole("region", { name: "This week" });
    expect(screen.queryByRole("region", { name: "Tasks" })).toBeNull();

    grip.focus();
    await userEvent.keyboard("{ArrowDown}");
    await waitFor(() =>
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        {
          cards: expect.arrayContaining([
            tasks,
            { col: 0, h: 1, ref: "week", row: 1, w: 1 },
            { col: 0, h: 1, ref: "chantiers", row: 5, w: 1 },
          ]),
        },
      ]),
    );

    snapshot = SNAPSHOT;
    await act(() => client.invalidateQueries(snapshotQuery("/w")));
    expect(placement(await screen.findByRole("region", { name: "Tasks" }))).toEqual({
      column: "1 / span 2",
      row: "3 / span 3",
    });
    expect(placement(week).row).toBe("2 / span 1");
    expect(placement(chantiers).row).toBe("6 / span 1");
  });

  it("moves past a hidden full-width reservation in either direction without changing it", async () => {
    const hidden = { col: 0, h: 3, ref: "charts/card", row: 3, w: 2 };
    const weekCell = { col: 0, h: 2, ref: "week", row: 1, w: 2 };
    const { calls } = await renderDashboard([weekCell, hidden]);
    const grip = await screen.findByRole("button", { name: /^Move or resize This week/u });
    const week = screen.getByRole("region", { name: "This week" });

    grip.focus();
    await userEvent.keyboard("{ArrowDown}");
    expect(placement(week).row).toBe("7 / span 2");
    expect(screen.getByRole("status").textContent).toBe("column 1, row 7, 2 by 2 cells");

    await userEvent.keyboard("{ArrowUp}");
    expect(placement(week).row).toBe("2 / span 2");
    await waitFor(() =>
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        { cards: expect.arrayContaining([hidden, { ...weekCell, row: 6 }]) },
        { cards: expect.arrayContaining([hidden, weekCell]) },
      ]),
    );
  });

  it("keeps 100 saved cells editable without rendering or writing an extra card", async () => {
    const hidden = Array.from({ length: 99 }, (_, row) => ({
      col: 0,
      h: 1,
      ref: `plugin-${row}/card`,
      row: row + 4,
      w: 1,
    }));
    const tasks = { col: 0, h: 2, ref: "tasks", row: 0, w: 1 };
    const { calls, client } = await renderDashboard([tasks, ...hidden]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = screen.getByRole("region", { name: "Tasks" });
    expect(screen.getByText(/100-card limit includes hidden cards/u)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "This week" })).toBeNull();

    grip.focus();
    await userEvent.keyboard("{ArrowRight}");
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")?.body).toEqual({
        cards: [{ ...tasks, col: 1 }, ...hidden],
      }),
    );
    await act(() => client.invalidateQueries(dashboardLayoutQuery("/w")));
    expect(placement(card).column).toBe("2 / span 1");
    expect(screen.queryByRole("region", { name: "This week" })).toBeNull();
  });

  it("keeps valid edits saveable when no new card fits within the saved grid", async () => {
    const reserved = Array.from({ length: 41 }, (_, index) => ({
      col: 0,
      h: 24,
      ref: `plugin-${index}/card`,
      row: 24 * index,
      w: 2,
    }));
    const tasks = { col: 0, h: 24, ref: "tasks", row: 984, w: 2 };
    const { calls } = await renderDashboard([...reserved, tasks]);
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    expect(screen.getByText(/dashboard has no room/u)).toBeTruthy();
    expect(screen.queryByRole("region", { name: "This week" })).toBeNull();

    grip.focus();
    await userEvent.keyboard("{Shift>}{ArrowUp}{/Shift}");
    await waitFor(() => {
      const cards = calls.find((call) => call.method === "PUT")?.body;
      expect(cards).toEqual({ cards: [{ ...tasks, h: 23 }, ...reserved] });
    });
  });

  it("shows a newer move while the earlier PUT is held, and persists the newer move last", async () => {
    const first = responseGate();
    const firstReceived = responseGate();
    let disk: unknown = { cards: [{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }] };
    let writes = 0;
    const { client } = await renderDashboard([], {
      "GET /api/dashboard/layout": () => disk,
      "PUT /api/dashboard/layout": async ({ body }) => {
        if (++writes === 1) {
          firstReceived.open();
          await first.wait;
        }
        disk = body;
        return disk;
      },
    });
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = await screen.findByRole("region", { name: "Tasks" });
    grip.focus();

    try {
      await userEvent.keyboard("{ArrowRight}");
      await firstReceived.wait;
      await userEvent.keyboard("{ArrowDown}");
      expect(placement(card)).toEqual({ column: "2 / span 1", row: "2 / span 2" });
      expect(writes).toBe(1);
    } finally {
      first.open();
    }

    await waitFor(() => expect(writes).toBe(2));
    await act(() => client.invalidateQueries(dashboardLayoutQuery("/w")));
    expect(disk).toMatchObject({
      cards: expect.arrayContaining([{ col: 1, h: 2, ref: "tasks", row: 1, w: 1 }]),
    });
    expect(placement(card)).toEqual({ column: "2 / span 1", row: "2 / span 2" });
  });

  it("does not paint an old GET over a move even when the network answers it before the PUT", async () => {
    const stale = responseGate();
    const staleReceived = responseGate();
    const save = responseGate();
    const saveReceived = responseGate();
    const layout = dashboardLayoutQuery("/w");
    const moved = { col: 1, h: 2, ref: "tasks", row: 0, w: 1 };
    let disk: unknown = { cards: [{ ...moved, col: 0 }] };
    let holdFirstRefetch = false;
    const { client } = await renderDashboard([], {
      "GET /api/dashboard/layout": async () => {
        const snapshot = disk;
        if (holdFirstRefetch) {
          holdFirstRefetch = false;
          staleReceived.open();
          await stale.wait;
        }
        return snapshot;
      },
      "PUT /api/dashboard/layout": async ({ body }) => {
        saveReceived.open();
        await save.wait;
        disk = body;
        return disk;
      },
    });
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = await screen.findByRole("region", { name: "Tasks" });
    const originalFetch = apiClient.getConfig().fetch ?? fetch;
    const layoutGetStarts: unknown[] = [];
    apiClient.setConfig({
      fetch: (input, init) => {
        if (
          input instanceof Request &&
          input.method === "GET" &&
          new URL(input.url).pathname === "/api/dashboard/layout"
        ) {
          layoutGetStarts.push(disk);
        }
        return originalFetch(input, init);
      },
    });
    let secondRefetch: Promise<void> | undefined;
    try {
      holdFirstRefetch = true;
      const firstRefetch = client.invalidateQueries(layout);
      await staleReceived.wait;
      grip.focus();
      await userEvent.keyboard("{ArrowRight}");
      await saveReceived.wait;
      await act(async () => {
        stale.open();
        await firstRefetch;
      });
      expect(client.getQueryData(layout.queryKey)).toMatchObject({
        cards: expect.arrayContaining([moved]),
      });
      expect(placement(card).column).toBe("2 / span 1");

      await act(async () => {
        secondRefetch = client.invalidateQueries(layout);
      });
      expect(layoutGetStarts).toHaveLength(1);
    } finally {
      stale.open();
      save.open();
      await act(() => secondRefetch);
      apiClient.setConfig({ fetch: originalFetch });
    }
    expect(layoutGetStarts).toEqual([{ cards: [{ ...moved, col: 0 }] }, disk]);
    expect(client.getQueryData(layout.queryKey)).toMatchObject({
      cards: expect.arrayContaining([moved]),
    });
    expect(placement(card).column).toBe("2 / span 1");
  });

  it("restores the saved layout when the last write is refused", async () => {
    const reply = responseGate();
    const cardCell = { col: 0, h: 2, ref: "tasks", row: 0, w: 1 };
    const { calls } = await renderDashboard([cardCell], {
      "PUT /api/dashboard/layout": async () => {
        await reply.wait;
        return Response.json({ error: "could not save layout" }, { status: 409 });
      },
    });
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    const card = await screen.findByRole("region", { name: "Tasks" });
    try {
      grip.focus();
      await userEvent.keyboard("{ArrowRight}");
      expect(placement(card).column).toBe("2 / span 1");
    } finally {
      reply.open();
    }
    await waitFor(() => expect(placement(card).column).toBe("1 / span 1"));
    expect(
      calls.filter((call) => call.method === "GET" && call.path === "/api/dashboard/layout"),
    ).toHaveLength(2);
  });

  it("keeps a drag with the first pointer when a second pointer moves, cancels and presses", async () => {
    const { calls } = await renderDashboard([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]);
    const tasks = await screen.findByRole("region", { name: "Tasks" });
    const week = screen.getByRole("region", { name: "This week" });
    const { grid, head } = dashboardPointer(tasks);
    const otherHead = week.querySelector(".ov-card-head") as HTMLElement;

    fireEvent.pointerDown(head, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(otherHead, { clientX: 220, clientY: 20, pointerId: 2 });
    expect(placement(tasks).column).toBe("1 / span 1");
    fireEvent.pointerCancel(otherHead, { pointerId: 2 });
    fireEvent.pointerDown(otherHead, { button: 0, clientX: 20, clientY: 230, pointerId: 2 });
    fireEvent.pointerMove(grid, { clientX: 220, clientY: 20, pointerId: 1 });
    expect(placement(tasks).column).toBe("2 / span 1");
    fireEvent.pointerUp(otherHead, { pointerId: 2 });
    expect(placement(tasks).column).toBe("2 / span 1");
    fireEvent.pointerUp(grid, { pointerId: 1 });
    await waitFor(() => {
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        { cards: expect.arrayContaining([{ col: 1, h: 2, ref: "tasks", row: 0, w: 1 }]) },
      ]);
    });
  });

  it("cancels a lost capture without saving and lets a new gesture commit", async () => {
    const { calls } = await renderDashboard([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]);
    const tasks = await screen.findByRole("region", { name: "Tasks" });
    const { grid, head } = dashboardPointer(tasks);

    fireEvent.pointerDown(head, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(grid, { clientX: 220, clientY: 20, pointerId: 1 });
    expect(placement(tasks).column).toBe("2 / span 1");
    fireEvent.lostPointerCapture(grid, { pointerId: 2 });
    expect(placement(tasks).column).toBe("2 / span 1");
    fireEvent.lostPointerCapture(grid, { pointerId: 1 });
    expect(placement(tasks).column).toBe("1 / span 1");
    fireEvent.pointerUp(grid, { pointerId: 1 });

    fireEvent.pointerDown(head, { button: 0, clientX: 20, clientY: 20, pointerId: 2 });
    fireEvent.pointerMove(grid, { clientX: 20, clientY: 125, pointerId: 2 });
    fireEvent.pointerUp(grid, { pointerId: 2 });
    await waitFor(() =>
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        { cards: expect.arrayContaining([{ col: 0, h: 2, ref: "tasks", row: 1, w: 1 }]) },
      ]),
    );
  });

  it("discards the draft when the card being dragged disappears and unlocks the rest of the grid", async () => {
    let snapshot = SNAPSHOT;
    const { calls, client } = await renderDashboard(
      [
        { col: 0, h: 2, ref: "tasks", row: 0, w: 1 },
        { col: 0, h: 2, ref: "week", row: 2, w: 1 },
      ],
      { "GET /api/snapshot": () => snapshot },
    );
    const tasks = await screen.findByRole("region", { name: "Tasks" });
    const week = screen.getByRole("region", { name: "This week" });
    const { grid, head } = dashboardPointer(tasks);
    const weekHead = week.querySelector(".ov-card-head") as HTMLElement;
    fireEvent.pointerDown(head, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(grid, { clientX: 20, clientY: 230, pointerId: 1 });
    expect(placement(week).row).toBe("5 / span 2");

    snapshot = NO_OPEN_TASKS;
    await act(() => client.invalidateQueries(snapshotQuery("/w")));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Tasks" })).toBeNull());
    expect(placement(week).row).toBe("3 / span 2");

    fireEvent.pointerDown(weekHead, { button: 0, clientX: 20, clientY: 230, pointerId: 2 });
    fireEvent.pointerUp(weekHead, { pointerId: 1 });
    fireEvent.pointerMove(grid, { clientX: 220, clientY: 230, pointerId: 2 });
    fireEvent.pointerUp(grid, { pointerId: 2 });
    await waitFor(() =>
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        { cards: expect.arrayContaining([{ col: 1, h: 2, ref: "week", row: 2, w: 1 }]) },
      ]),
    );
  });

  it("keeps a late layout update to another card when committing a drag", async () => {
    const tasksCell = { col: 0, h: 2, ref: "tasks", row: 0, w: 1 };
    const weekCell = { col: 0, h: 2, ref: "week", row: 2, w: 1 };
    let saved = [tasksCell, weekCell];
    const { calls, client } = await renderDashboard([], {
      "GET /api/dashboard/layout": () => ({ cards: saved }),
    });
    const tasks = await screen.findByRole("region", { name: "Tasks" });
    const week = screen.getByRole("region", { name: "This week" });
    const { grid, head } = dashboardPointer(tasks);

    fireEvent.pointerDown(head, { button: 0, clientX: 20, clientY: 20, pointerId: 1 });
    fireEvent.pointerMove(grid, { clientX: 220, clientY: 20, pointerId: 1 });
    expect(placement(tasks).column).toBe("2 / span 1");

    const updatedWeek = { ...weekCell, row: 4 };
    saved = [tasksCell, updatedWeek];
    await act(() => client.invalidateQueries(dashboardLayoutQuery("/w")));
    await waitFor(() => expect(placement(week).row).toBe("5 / span 2"));
    expect(placement(tasks).column).toBe("2 / span 1");

    fireEvent.pointerUp(grid, { pointerId: 1 });
    await waitFor(() =>
      expect(calls.filter((call) => call.method === "PUT").map((call) => call.body)).toEqual([
        { cards: expect.arrayContaining([{ ...tasksCell, col: 1 }, updatedWeek]) },
      ]),
    );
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

  it("keeps a lens's saved cell while its inventory has not loaded", async () => {
    const inventory = responseGate();
    const lensCell = { col: 0, h: 1, ref: "lens:deploys", row: 0, w: 1 };
    const { calls } = await renderDashboard(
      [lensCell, { col: 0, h: 2, ref: "tasks", row: 0, w: 1 }],
      {
        "GET /api/lenses": async () => {
          await inventory.wait;
          return { lenses: [DEPLOYS] };
        },
      },
    );
    try {
      const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
      grip.focus();
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() =>
        expect(calls.find((call) => call.method === "PUT")?.body).toMatchObject({
          cards: expect.arrayContaining([lensCell]),
        }),
      );
    } finally {
      inventory.open();
    }
    const lens = await screen.findByRole("region", { name: "Deploys this week" });
    expect(placement(lens)).toEqual({ column: "1 / span 1", row: "1 / span 1" });
  });

  it("frees a deleted lens's saved cell for the next layout edit", async () => {
    let items = [DEPLOYS];
    const { calls } = await renderDashboard(
      [
        { col: 0, h: 2, ref: "tasks", row: 1, w: 1 },
        { col: 0, h: 1, ref: "lens:deploys", row: 0, w: 1 },
      ],
      {
        "DELETE /api/lenses/:id": ({ params }) => {
          items = items.filter((i) => i.id !== params.id);
          return { removed: params.id };
        },
        "GET /api/lenses": () => ({ lenses: items }),
      },
    );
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
    const grip = await screen.findByRole("button", { name: /^Move or resize Tasks/u });
    grip.focus();
    await userEvent.keyboard("{ArrowUp}");
    await waitFor(() =>
      expect(calls.find((call) => call.method === "PUT")?.body).toMatchObject({
        cards: expect.arrayContaining([{ col: 0, h: 2, ref: "tasks", row: 0, w: 1 }]),
      }),
    );
    expect(calls.find((call) => call.method === "PUT")?.body).not.toMatchObject({
      cards: expect.arrayContaining([expect.objectContaining({ ref: "lens:deploys" })]),
    });
  });
});
