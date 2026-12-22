import { configureApi } from "@overlord/api/client";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import snapshot from "@overlord/api/testing/fixtures/snapshot.json";
import { pluginRoutes, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode, useState } from "react";
import { expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { webPlatform } from "@/platform";
import { closeOfTab } from "@/test/dockTabs";
import { DockFrame } from "../Dock";
import { DockProvider, useDock } from "../DockProvider";
import { ItemSlot } from "./ItemSlot";

function SelectedTicket() {
  const [selected, setSelected] = useState<string | null>("t1");
  // Exercise a page mounting in a measured shell, rather than the controller's deferred opens.
  if (useDock().frameWidth === null) {
    return null;
  }
  return (
    <>
      {selected === null ? <p>No ticket selected</p> : null}
      <ItemSlot
        close={() => setSelected(null)}
        kind="ticket"
        select={setSelected}
        selected={selected}
        title="Review the PR"
      >
        <p>Ticket details</p>
      </ItemSlot>
    </>
  );
}

it("shows the initially selected ticket and lets its tab clear the selection under StrictMode", async () => {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  configureApi(webPlatform, queryClient);
  serve({
    ...pluginRoutes({ ...REFERENCE_VIEW, plugins: [] }),
    "GET /api/dashboard/layout": () => ({ cards: [] }),
    "GET /api/snapshot": () => snapshot,
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: createRootRoute({
      component: () => (
        <DockProvider main={null} project="/w" workspace="w">
          <DockFrame>
            <SelectedTicket />
          </DockFrame>
        </DockProvider>
      ),
    }),
  });
  await router.load();
  render(
    <StrictMode>
      <QueryClientProvider client={queryClient}>
        <TooltipProvider delay={0}>
          <RouterProvider router={router} />
        </TooltipProvider>
      </QueryClientProvider>
    </StrictMode>,
  );

  const tab = await screen.findByRole("tab", { name: "Review the PR" });
  expect(tab.getAttribute("aria-selected")).toBe("true");
  const panel = screen.getByRole("tabpanel", { name: "Review the PR" });
  expect(within(panel).getByText("Ticket details")).toBeTruthy();

  await userEvent.click(await closeOfTab("Review the PR", "Close Review the PR (Delete)"));
  expect(await screen.findByText("No ticket selected")).toBeTruthy();
  expect(screen.queryByRole("tab", { name: "Review the PR" })).toBeNull();
});
