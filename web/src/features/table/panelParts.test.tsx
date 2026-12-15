import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DockFrame } from "@/features/dock/Dock";
import { DockProvider } from "@/features/dock/DockProvider";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { usePanelFocus } from "./panelParts";

const hrefOf = (key: string) => `#${key}`;

/** A list page of one row whose panel is an item tab of the dock, as the Tasks page draws it. */
function Page() {
  const [shown, setShown] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const panel = usePanelFocus({
    shown,
    drawn: shown !== null,
    hrefOf,
    fallback: heading,
    sheet: useDockSheet(),
  });
  return (
    <>
      <h1 ref={heading} tabIndex={-1}>
        Tasks
      </h1>
      <a
        data-primary=""
        href={hrefOf("one")}
        onClick={(event) => {
          event.preventDefault();
          setShown("one");
        }}
      >
        Row one
      </a>
      <ItemSlot
        close={() => setShown(null)}
        kind="ticket"
        select={setShown}
        selected={shown}
        title="Row one"
      >
        {shown === null ? null : (
          <section aria-label="Row one's panel" ref={panel} tabIndex={-1}>
            Its facts
          </section>
        )}
      </ItemSlot>
    </>
  );
}

beforeEach(() => {
  window.localStorage.clear();
  serve({ "GET /api/snapshot": () => fixture });
});
afterEach(cleanup);

describe("the focus that follows a row's panel", () => {
  // jsdom lays nothing out: the frame measures 0px, too narrow for the column, so the dock is its sheet.
  it("goes back to the row that opened the dock's sheet when the sheet's Close shuts it", async () => {
    const root = createRootRoute({
      component: () => (
        <DockProvider main={null} project="/test/workspace">
          <DockFrame>
            <Page />
          </DockFrame>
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
    await userEvent.click(await screen.findByRole("link", { name: "Row one" }));
    const sheet = await screen.findByRole("dialog", { name: "Side panel" });
    await within(sheet).findByRole("region", { name: "Row one's panel" });
    await userEvent.click(within(sheet).getByRole("button", { name: "Close" }));
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("link", { name: "Row one" })),
    );
  });
});
