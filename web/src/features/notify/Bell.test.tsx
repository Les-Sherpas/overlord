import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { notifications, postFailure, postNotice } from "@/lib/notify";
import { stubMatchMedia } from "@/test/matchMedia";
import { NotifyBell } from "./Bell";
import { NotifyLayer } from "./NotifyLayer";
import { NotifyShell } from "./NotifyShell";

const PROJECT = "/test/workspace";
let snapshot: unknown = { ...fixture, asks: [] };
const ASK = fixture.asks[0];

beforeEach(() => {
  stubMatchMedia(false);
  snapshot = { ...fixture, asks: [] };
  serve({ "GET /api/snapshot": () => snapshot });
});

/** What the dock shows, read from outside the bell. */
function DockProbe() {
  const dock = useDock();
  return (
    <p data-testid="dock">
      {dock.visible ? "open" : "folded"}:{dock.active}
    </p>
  );
}

function renderShell() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <NotifyShell />
        <NotifyBell variant="header" />
        <DockProbe />
        <NotifyLayer />
      </DockProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return { queryClient, view };
}

describe("the bell", () => {
  it("counts what is unread, and names the count for a screen reader", async () => {
    renderShell();
    expect(await screen.findByRole("button", { name: "Notifications" })).toBeTruthy();
    act(() => {
      postNotice({ area: "PRs", cause: "agent", kind: "info", title: "Opened PR #1204" });
      postNotice({ area: "PRs", cause: "agent", kind: "info", title: "Merged PR #1204" });
    });
    const bell = await screen.findByRole("button", { name: "Notifications, 2 unread" });
    expect(bell.textContent).toBe("2");
    act(() => notifications.markAllRead());
    expect(screen.getByRole("button", { name: "Notifications" })).toBeTruthy();
  });

  it("says when something needs the owner, and counts the open asks of the snapshot", async () => {
    snapshot = fixture;
    renderShell();
    const bell = await screen.findByRole("button", {
      name: `Notifications, ${fixture.asks.length} unread, something needs you`,
    });
    expect(bell).toBeTruthy();
  });

  it("opens the centre as the dock's Notifications tab, and closes it the second time", async () => {
    renderShell();
    const user = userEvent.setup();
    const bell = await screen.findByRole("button", { name: "Notifications" });
    expect(screen.getByTestId("dock").textContent).toBe("open:dashboard");
    await user.click(bell);
    expect(screen.getByTestId("dock").textContent).toBe("open:notifications");
    expect(bell.getAttribute("aria-pressed")).toBe("true");
    await user.click(bell);
    expect(screen.getByTestId("dock").textContent).toBe("open:dashboard");
  });

  it("opens and closes the centre with Alt+N", async () => {
    renderShell();
    await screen.findByRole("button", { name: "Notifications" });
    const user = userEvent.setup();
    await user.keyboard("{Alt>}n{/Alt}");
    expect(screen.getByTestId("dock").textContent).toBe("open:notifications");
    await user.keyboard("{Alt>}n{/Alt}");
    expect(screen.getByTestId("dock").textContent).toBe("open:dashboard");
  });

  it("pops nothing over the centre while it is open, and shows what waited once it closes", async () => {
    renderShell();
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Notifications" }));
    act(() => void postFailure("Couldn't sign out", "", { area: "Account" }));
    expect(screen.queryByRole("alert")).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Notifications/u }));
    expect(screen.getByRole("alert").textContent).toContain("Couldn't sign out");
  });
});

describe("a session's new question", () => {
  it("pops nothing up when it arrives: the bell counts it, as the Questions dock lists it", async () => {
    snapshot = fixture;
    const { queryClient } = renderShell();
    await screen.findByRole("button", { name: /something needs you/u });
    snapshot = {
      ...fixture,
      asks: [...fixture.asks, { ...ASK, id: 9001, session: "Bob" }],
    };
    await act(() => queryClient.invalidateQueries());
    await screen.findByRole("button", {
      name: `Notifications, ${fixture.asks.length + 1} unread, something needs you`,
    });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
