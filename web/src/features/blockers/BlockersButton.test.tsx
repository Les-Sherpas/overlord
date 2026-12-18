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
import { beforeEach, describe, expect, it, vi } from "vitest";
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
    "POST /api/blockers/:id/allow": ({ params }) => ({
      grant: null,
      id: `B${params.id}`,
      rule_on: true,
    }),
    "POST /api/guard-grants/:id/revoke": ({ params }) => ({ id: Number(params.id), revoked: true }),
    "POST /api/sessions/:id/prompt": () => ({ ok: true }),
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

  it("shows each entry's ID chip and what clears it, and copies the ID the main session resolves", async () => {
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: write },
    });
    renderButton();
    const list = await openList();
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.querySelector('[data-slot="note-id"]')?.textContent)).toEqual([
      "D:billing-v2:db-migration",
      "B12",
      "B13",
      "B15",
      "B14",
    ]);
    expect(rows.map((r) => r.querySelector('[data-slot="clears-when"]')?.textContent)).toEqual([
      "clears when task db-migration closes",
      "clears when probe staging-green passes",
      "clears when Cy's next call passes or its turn ends",
      "clears only by hand (your call)",
      "clears when Ann records what it waits on",
    ]);
    await userEvent.click(within(list).getByRole("button", { name: "Copy card ID B13" }));
    expect(write).toHaveBeenCalledWith("B13");
    expect(await within(list).findByRole("button", { name: "Copied B13" })).toBeTruthy();
    expect(calls.some((c) => c.method === "POST")).toBe(false);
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

  it("offers Done only on a parked card nothing can watch", async () => {
    renderButton();
    const list = await openList();
    expect(
      within(list).getByRole("button", { name: /^Done: Parked until the user/u }),
    ).toBeTruthy();
    expect(
      within(list).queryByRole("button", { name: /^Clear: Parked until the user/u }),
    ).toBeNull();
    await userEvent.click(
      within(list).getByRole("button", { name: /^Done: Parked until the user/u }),
    );
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/blockers/15/clear",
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

  it("allows a refused call once from the split button, and longer from its menu", async () => {
    renderButton();
    const list = await openList();
    await userEvent.click(
      within(list).getByRole("button", { name: /^Allow once: The guard refused/u }),
    );
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { scope: "once" },
        path: "/api/blockers/13/allow",
        query: { project: PROJECT },
      }),
    );
    await userEvent.click(
      within(list).getByRole("button", { name: /^More ways to allow: The guard refused/u }),
    );
    expect(await screen.findByRole("menuitem", { name: /Allow forever/u })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Allow for this session" })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: "Allow for 30 min" }));
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "POST").at(-1)).toMatchObject({
        body: { scope: "minutes" },
        path: "/api/blockers/13/allow",
      }),
    );
  });

  it("shows a rule card's pass with Revoke and links to the rule's switch in Settings", async () => {
    renderButton();
    const list = await openList();
    expect(list.textContent).toContain("Allowed for this session");
    await userEvent.click(within(list).getByRole("button", { name: /^Revoke: /u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/guard-grants/4/revoke",
      }),
    );
    const link = within(list).getByRole("link", { name: /its switch in Settings/u });
    expect(link.getAttribute("href")).toContain("/settings");
    expect(link.getAttribute("href")).toContain("q=guard.rule.git-push-protected");
  });

  it("offers no Allow on a card whose rule is already off, nor on any other card", async () => {
    const [first, second, rule, ...rest] = BLOCKERS;
    if (rule?.rule == null || first === undefined || second === undefined) {
      throw new Error("the fixture's third card is a rule card");
    }
    blockers = [first, second, { ...rule, rule: { ...rule.rule, grants: [], on: false } }, ...rest];
    renderButton();
    const list = await openList();
    expect(within(list).queryByRole("button", { name: /^Allow once/u })).toBeNull();
    expect(list.textContent).toContain("Rule off for every session");
  });

  it("asks the main session to switch a provider-incident card's session to a model that works", async () => {
    const [first] = BLOCKERS;
    if (first === undefined) throw new Error("the fixture has a card");
    blockers = [
      {
        ...first,
        clears: { kind: "provider", ref: null },
        detail: "429 rate limit exceeded",
        id: "B21",
        kind: "broken-infra",
        name: "provider-incident",
        prose: "Bob is stuck on the model provider: 429 rate limit exceeded",
        session: "Bob",
        slug: "cache-bust",
        tone: "danger",
      },
    ];
    renderButton();
    const list = await openList();
    expect(within(list).getByText("clears when the model provider recovers")).toBeTruthy();
    const ask = within(list).getByRole("button", { name: "Ask the lead to switch Bob's model…" });
    expect(ask.textContent).toBe("Switch Bob's model");
    await userEvent.click(ask);
    await userEvent.click(await screen.findByRole("button", { name: "Ask" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: {
          message:
            'Bob is stuck on the model provider: the provider answers "429 rate limit exceeded". Switch Bob to a model that works so it can carry on.',
        },
        path: "/api/sessions/Lead/prompt",
      }),
    );
  });

  it("offers no model switch on any other card", async () => {
    renderButton();
    const list = await openList();
    expect(within(list).queryByRole("button", { name: /switch .*'s model/u })).toBeNull();
  });
});
