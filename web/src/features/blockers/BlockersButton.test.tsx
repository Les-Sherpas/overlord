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
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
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
    "POST /api/task-deps/clear": () => ({ cleared: true, id: "D:billing-v2:db-migration" }),
  });
});

function renderButton() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <BlockersButton />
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

async function openList() {
  await userEvent.click(await screen.findByRole("button", { name: /blockers?$/u }));
  return await screen.findByRole("dialog", { name: "Blockers" });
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
});

describe("the Blockers list", () => {
  it("lists every entry oldest first, whatever order they arrive in, with its kind chip, and shows the probe, the detail and the ladder's last rung", async () => {
    blockers = BLOCKERS.toReversed();
    renderButton();
    const list = await openList();
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.querySelector("p")?.textContent)).toEqual([
      "billing-v2 waits on db-migration",
      "Waiting for staging to answer.",
      "The guard refused a force push to main.",
      BLOCKERS[3]?.prose,
      "Ann stopped with no question, link or card.",
    ]);
    expect(rows[0]?.textContent).toContain("waits on task");
    expect(rows[1]?.getAttribute("data-bar")).toBe("warn");
    expect(rows[1]?.textContent).toContain("checked 7×");
    expect(rows[1]?.textContent).toContain("curl -fsS");
    expect(rows[2]?.textContent).toContain("git push --force origin main");
    expect(rows[4]?.getAttribute("data-bar")).toBe("danger");
    expect(rows[4]?.textContent).toContain("Told the user");
    expect(rows[0]?.textContent).not.toContain("Told the user");
  });

  it("clears a card through its route", async () => {
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: /^Clear: The guard refused/u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/blockers/13/clear",
        query: { project: PROJECT },
      }),
    );
  });

  it("links each row to its task's session chat by the task name, not the agent's", async () => {
    renderButton();
    const list = await openList();
    const link = within(list).getByRole("link", { name: "hotfix-login" });
    expect(link.getAttribute("href")).toContain("/sessions/Cy");
    expect(within(list).queryByText(/Cy ·/u)).toBeNull();
  });

  it("clears a task link through the task-deps route with its two slugs", async () => {
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: /^Clear: billing-v2 waits/u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { on_slug: "db-migration", slug: "billing-v2" },
        path: "/api/task-deps/clear",
      }),
    );
  });
});
