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
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DockProvider, useDockReaders } from "@/features/dock/DockProvider";
import { FloatingWork } from "@/features/notify/WorkSlot";
import { ANSWER_HOLD_MS, resetHeldAnswers } from "@/features/readers/heldAnswers";
import { notifications, postNotice } from "@/lib/notify";
import { BlockersButton } from "./BlockersButton";
import { BlockersTab } from "./BlockersTab";
import { BLOCKERS, TICKET_CLOSED_WAIT } from "./fixtures";

const PROJECT = "/test/workspace";

let blockers: readonly BlockerJson[] = BLOCKERS;
let calls: Call[] = [];
let clearStatus = 200;
let snapshotGate: Promise<void> | null = null;

beforeEach(() => {
  window.localStorage.clear();
  resetHeldAnswers();
  blockers = BLOCKERS;
  clearStatus = 200;
  snapshotGate = null;
  calls = serve({
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": async () => {
      await snapshotGate;
      return { ...fixture, blockers };
    },
    "POST /api/blockers/:id/clear": ({ params }) => {
      if (clearStatus !== 200) {
        return Response.json({ error: "origin or csrf check failed" }, { status: clearStatus });
      }
      const id = `B${params.id}`;
      blockers = blockers.filter((card) => card.id !== id);
      return { cleared: true, id };
    },
    "POST /api/blockers/:id/allow": ({ params }) => ({
      grant: null,
      id: `B${params.id}`,
      rule_on: true,
    }),
    "POST /api/guard-grants/:id/revoke": ({ params }) => ({ id: Number(params.id), revoked: true }),
    "POST /api/sessions/:id/prompt": () => ({ ok: true }),
  });
});

afterEach(() => {
  vi.useRealTimers();
});

/** Opens the Blockers tab at the list, or at the reader of `item`, once mounted. */
function Opener({ item }: { readonly item: string | null }) {
  const readers = useDockReaders();
  return (
    <button onClick={() => readers.open("blockers", item)} type="button">
      open blockers
    </button>
  );
}

async function renderTab(item: string | null = null) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <Opener item={item} />
        <BlockersButton />
        <BlockersTab />
        <FloatingWork />
      </DockProvider>
    ),
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const result = render(
    <QueryClientProvider client={client}>
      <RouterProvider
        router={createRouter({
          history: createMemoryHistory({ initialEntries: ["/"] }),
          routeTree: root,
        })}
      />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole("button", { name: "open blockers" }));
  return result;
}

describe("the Blockers list", () => {
  it("shows one row per card, oldest first whatever order they arrive in, each with its ID and what clears it", async () => {
    blockers = BLOCKERS.toReversed();
    await renderTab();
    const rows = await screen.findAllByRole("listitem");
    expect(rows.map((row) => row.querySelector("p")?.textContent)).toEqual([
      "billing-v2 waits on db-migration",
      "Waiting for staging to answer.",
      "The guard refused a force push to main.",
      BLOCKERS[3]?.prose,
      "Ann stopped with no question, link or card.",
    ]);
    expect(rows.map((row) => row.querySelector('[data-slot="clears-when"]')?.textContent)).toEqual([
      "clears when task db-migration closes",
      "clears when probe staging-green passes",
      "clears when Cy's next call passes or its turn ends",
      "clears only by hand (your call)",
      "clears when Ann records what it waits on or works again",
    ]);
    expect(rows[0]?.textContent).toContain("B11");
    expect(rows[0]?.textContent).toContain("waits on task");
  });

  it("keeps the list to the sentence and the clears line: the detail, probe and rule wait for the reader", async () => {
    await renderTab();
    const rows = await screen.findAllByRole("listitem");
    expect(rows[1]?.querySelector("[data-bar]")?.getAttribute("data-bar")).toBe("warn");
    expect(rows[2]?.textContent).not.toContain("git push --force");
    expect(rows[1]?.textContent).not.toContain("curl -fsS");
    expect(rows[4]?.querySelector("[data-bar]")?.getAttribute("data-bar")).toBe("danger");
  });

  it("draws a ticket-closed wait without the amber line, its probe on the clears line", async () => {
    blockers = [TICKET_CLOSED_WAIT];
    await renderTab();
    const [row] = await screen.findAllByRole("listitem");
    expect(row?.querySelector('[data-slot="clears-when"]')?.textContent).toBe(
      "clears when probe ticket-closed passes",
    );
    expect(row?.querySelector("[data-bar]")).toBeNull();
  });

  it("heads the list with the number of open cards", async () => {
    await renderTab();
    expect(await screen.findByText("5 open")).toBeTruthy();
  });
});

describe("a Blocker's reader", () => {
  it("shows the whole condition in a warn box, with what to do, when the probe cannot run", async () => {
    await renderTab("B12");
    const clears = await screen.findByText(/Clears when probe staging-green passes/u);
    const box = clears.closest('[data-slot="blocker-clears"]');
    expect(box?.getAttribute("data-tone")).toBe("warn");
    expect(box?.textContent).toContain("Clear the card by hand once the condition holds");
    expect(clears.className).not.toContain("truncate");
  });

  it("draws a ticket-closed wait's condition quietly", async () => {
    blockers = [TICKET_CLOSED_WAIT];
    await renderTab("B42");
    const box = (await screen.findByText(/Clears when probe ticket-closed passes/u)).closest(
      '[data-slot="blocker-clears"]',
    );
    expect(box?.getAttribute("data-tone")).toBe("plain");
  });

  it("draws the condition quietly when nothing is wrong with it", async () => {
    await renderTab("B11");
    const box = (await screen.findByText(/Clears when task db-migration closes/u)).closest(
      '[data-slot="blocker-clears"]',
    );
    expect(box?.getAttribute("data-tone")).toBe("plain");
  });

  it("copies the always-visible ID and shows the probe with its script folded", async () => {
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: write },
    });
    await renderTab("B12");
    await userEvent.click(await screen.findByRole("button", { name: "Copy card ID B12" }));
    expect(write).toHaveBeenCalledWith("B12");
    const probe = document.querySelector('[data-slot="blocker-probe"]');
    expect(probe?.textContent).toContain("Staging healthy");
    expect(probe?.textContent).toContain("url=https://staging.example.test/healthz");
    expect(screen.getByText(/^Script · 2 lines$/u).closest("details")?.open).toBe(false);
  });

  it("shows a refused call in mono and the rule with its pass, Revoke and its switch in Settings", async () => {
    await renderTab("B13");
    const detail = await screen.findByText("git push --force origin main");
    expect(detail.className).toContain("font-mono");
    expect(document.querySelector('[data-slot="blocker-rule"]')?.textContent).toContain(
      "Allowed for this session",
    );
    await userEvent.click(screen.getByRole("button", { name: /^Revoke: /u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/guard-grants/4/revoke",
      }),
    );
    expect(
      screen.getByRole("link", { name: /its switch in Settings/u }).getAttribute("href"),
    ).toContain("q=guard.rule.git-push-protected");
  });

  it("shows only the last lines of a long detail and all of it on request", async () => {
    const [first] = BLOCKERS;
    if (first === undefined) throw new Error("the fixture has a card");
    const lines = Array.from({ length: 20 }, (_, index) => `line ${index + 1}`);
    blockers = [{ ...first, detail: lines.join("\n"), name: "provider-incident" }];
    await renderTab("B11");
    const detail = await screen.findByText(/line 20/u);
    expect(detail.textContent?.split("\n")).toHaveLength(9);
    expect(detail.textContent).not.toContain("line 1\n");
    await userEvent.click(screen.getByRole("button", { name: "All 20" }));
    expect(detail.textContent?.split("\n")).toHaveLength(20);
  });

  it("offers the model switch of a provider incident as the primary action, and nothing like it elsewhere", async () => {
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
    await renderTab("B21");
    const ask = await screen.findByRole("button", { name: "Ask the lead to switch Bob's model…" });
    expect(ask.hasAttribute("data-reader-primary")).toBe(true);
    await userEvent.click(ask);
    await userEvent.click(await screen.findByRole("button", { name: "Ask" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/sessions/Lead/prompt",
      }),
    );
  });

  it("has no primary button on a card with no remedy", async () => {
    await renderTab("B13");
    await screen.findByText("git push --force origin main");
    expect(document.querySelector("[data-reader-primary]")).toBeNull();
  });

  it("links Open chat to the task's session", async () => {
    await renderTab("B13");
    const link = await screen.findByRole("link", { name: "Open Cy's chat" });
    expect(link.getAttribute("href")).toContain("/sessions/Cy");
  });

  it("offers Done only on a parked card nothing can watch", async () => {
    await renderTab("B15");
    expect(
      await screen.findByRole("button", { name: /^Done: Parked until the user/u }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Clear: Parked until the user/u })).toBeNull();
  });

  it("offers no Allow on a card whose rule is off", async () => {
    const [first, second, rule, ...rest] = BLOCKERS;
    if (rule?.rule == null || first === undefined || second === undefined) {
      throw new Error("the fixture's third card is a rule card");
    }
    blockers = [first, second, { ...rule, rule: { ...rule.rule, grants: [], on: false } }, ...rest];
    await renderTab("B13");
    await screen.findByText("Rule off for every session");
    expect(screen.queryByRole("button", { name: /^Allow once/u })).toBeNull();
  });
});

describe("clearing and allowing", () => {
  const refusal: BlockerJson = {
    ...TICKET_CLOSED_WAIT,
    clears: { kind: "declared-or-works", ref: "Ann" },
    id: "B51",
    kind: "broken-agent",
    name: "provider-refusal",
    probe: null,
    prose: "Ann ended its turn on a provider refusal.",
    target: null,
    tone: "danger",
  };

  it("sends a broken-agent Clear even after leaving the dock, updating Open and the badge before refresh", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    blockers = [refusal, TICKET_CLOSED_WAIT];
    const mounted = await renderTab(refusal.id);
    await user.click(await screen.findByRole("button", { name: /^Clear: Ann/u }));
    await user.click(screen.getByRole("button", { name: "2 blockers" }));
    expect(calls.some((call) => call.method === "POST")).toBe(false);
    let finishSnapshot!: () => void;
    snapshotGate = new Promise<void>((resolve) => {
      finishSnapshot = resolve;
    });
    try {
      await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
      expect(calls.filter((call) => call.method === "POST")).toMatchObject([
        { path: "/api/blockers/51/clear", query: { project: PROJECT } },
      ]);
      await user.click(await screen.findByRole("button", { name: "1 blocker" }));
      expect(await screen.findByText("1 open")).toBeTruthy();
      expect(screen.queryByText(refusal.prose)).toBeNull();
      expect(screen.getByText(TICKET_CLOSED_WAIT.prose)).toBeTruthy();
    } finally {
      finishSnapshot();
      snapshotGate = null;
    }
    mounted.unmount();

    const reloaded = await renderTab();
    expect(await screen.findByText("1 open")).toBeTruthy();
    expect(screen.queryByText(refusal.prose)).toBeNull();
    reloaded.unmount();

    blockers = [{ ...refusal, id: "B52" }, TICKET_CLOSED_WAIT];
    await renderTab();
    expect(await screen.findByText("2 open")).toBeTruthy();
    expect(screen.getByText("B52")).toBeTruthy();
    expect(screen.queryByText("B51")).toBeNull();
  });

  it("keeps Clear Undo reachable after closing the dock even when another action owns Undo", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    blockers = [refusal, TICKET_CLOSED_WAIT];
    await renderTab(refusal.id);
    act(() => {
      postNotice({
        area: "Tests",
        kind: "success",
        title: "Another change",
        undo: { ms: Infinity, run: vi.fn() },
      });
    });
    await user.click(await screen.findByRole("button", { name: /^Clear: Ann/u }));
    await user.click(screen.getByRole("button", { name: "2 blockers" }));
    expect(screen.getByRole("toolbar", { name: "Another change" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Undo answer" }));
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(calls.filter((call) => call.method === "POST")).toEqual([]);
  });

  it("restores a refused Clear with the reason and a retry instruction", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    clearStatus = 403;
    blockers = [refusal];
    await renderTab(refusal.id);
    await userEvent.click(await screen.findByRole("button", { name: /^Clear: Ann/u }));
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    const alert = await screen.findByText(/Couldn't clear B51: origin/u, {
      selector: "p[role=alert]",
    });
    expect(alert.textContent).toMatch(/Couldn't clear B51.*origin or csrf check failed.*reload/isu);
    expect(screen.getByRole("button", { name: "1 blocker" })).toBeTruthy();
    expect(screen.getByText(refusal.prose)).toBeTruthy();
  });

  it("holds a Clear for the Undo window, then sends it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await renderTab("B13");
    await userEvent.click(
      await screen.findByRole("button", { name: /^Clear: The guard refused/u }),
    );
    expect(calls.some((c) => c.method === "POST")).toBe(false);
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/blockers/13/clear",
        query: { project: PROJECT },
      }),
    );
  });

  it("sends nothing when the clear is undone inside the window", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await renderTab("B13");
    await userEvent.click(
      await screen.findByRole("button", { name: /^Clear: The guard refused/u }),
    );
    const undo = notifications.snapshot().entries.find((entry) => entry.notice.undo !== undefined);
    act(() => undo?.notice.undo?.run());
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS * 2));
    expect(calls.some((c) => c.method === "POST")).toBe(false);
  });

  it("allows a refused call once, and longer from the menu, each after the Undo window", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await renderTab("B13");
    await userEvent.click(
      await screen.findByRole("button", { name: /^More ways to allow: The guard refused/u }),
    );
    expect(await screen.findByRole("menuitem", { name: /Allow forever/u })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: "Allow for 30 min" }));
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { scope: "minutes" },
        path: "/api/blockers/13/allow",
      }),
    );
  });
});

describe("the ClearsWhen condition", () => {
  it("is shown whole in the reader, never cut with an ellipsis", async () => {
    await renderTab("B13");
    const condition = await screen.findByText(
      /Clears when Cy's next call passes or its turn ends/u,
    );
    const slot = condition.closest('[data-slot="clears-when"]');
    expect(slot?.querySelector(".truncate")).toBeNull();
  });
});
