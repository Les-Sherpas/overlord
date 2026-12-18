import type { BlockerJson } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { BlockersButton } from "./BlockersButton";
import { BLOCKERS } from "./fixtures";

const PROJECT = "/test/workspace";

let blockers: readonly BlockerJson[] = BLOCKERS;
let calls: Call[] = [];

beforeEach(() => {
  window.localStorage.clear();
  blockers = BLOCKERS;
  calls = serve({
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": () => ({ ...fixture, blockers }),
    "POST /api/blockers/:id/clear": ({ params }) => ({ cleared: true, id: `B${params.id}` }),
    "POST /api/blockers/:id/allow": ({ params }) => ({
      grant: null,
      id: `B${params.id}`,
      rule_on: true,
    }),
    "POST /api/guard-grants/:id/revoke": ({ params }) => ({ id: Number(params.id), revoked: true }),
    "POST /api/sessions/:id/prompt": () => ({ ok: true }),
  });
});

/** What the dock shows, for the tests to read: the active tab, and the Blockers tab's place. */
function DockProbe() {
  const dock = useDock();
  const place = dock.readers.placeOf("blockers");
  return (
    <output data-testid="dock">
      {dock.visible ? dock.active : "folded"}
      {place === null ? "" : ` ${place.view}`}
    </output>
  );
}

function renderButton() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <BlockersButton />
        <DockProbe />
      </DockProvider>
    ),
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider
        router={createRouter({
          history: createMemoryHistory({ initialEntries: ["/"] }),
          routeTree: root,
        })}
      />
    </QueryClientProvider>,
  );
}

describe("the Blockers button", () => {
  it("counts every open entry in the worst tone", async () => {
    renderButton();
    const button = await screen.findByRole("button", { name: "5 blockers" });
    expect(button.textContent).toBe("5");
    expect(button.getAttribute("data-tone")).toBe("danger");
  });

  it("draws the info tone for waits alone", async () => {
    blockers = BLOCKERS.slice(0, 2);
    renderButton();
    expect(
      (await screen.findByRole("button", { name: "2 blockers" })).getAttribute("data-tone"),
    ).toBe("info");
  });

  it("draws the warn tone when a rule is the worst", async () => {
    blockers = BLOCKERS.slice(0, 3);
    renderButton();
    expect(
      (await screen.findByRole("button", { name: "3 blockers" })).getAttribute("data-tone"),
    ).toBe("warn");
  });

  it("is hidden while nothing holds a task", async () => {
    blockers = [];
    renderButton();
    await waitFor(() => expect(calls.some((c) => c.path === "/api/snapshot")).toBe(true));
    expect(screen.queryByRole("button", { name: /blockers?$/u })).toBeNull();
  });

  it("toggles the dock's Blockers tab at its list", async () => {
    renderButton();
    const button = await screen.findByRole("button", { name: /blockers?$/u });
    await userEvent.click(button);
    expect(screen.getByTestId("dock").textContent).toBe("blockers list");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(button);
    expect(screen.getByTestId("dock").textContent).toBe("dashboard");
  });
});
