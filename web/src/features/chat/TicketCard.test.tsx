import type { Snapshot, TableTicket, UpgradeStatus } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { upgradeQuery } from "@overlord/api/upgrade/query";
import { NO_VOCAB } from "@overlord/api/vocab";
import type { Card } from "@overlord/core/chat/ticket-card";
import { upgradeView } from "@overlord/core/chat/ticket-view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { TicketCard } from "./TicketCard";

afterEach(cleanup);

const PROJECT = "/test/workspace";
const INSTALLED = "0.3.0";
const LATEST = "0.4.0";

type Row = Readonly<Record<string, unknown>>;

/** A ticket as `crates/overlord/src/store/tickets.rs` serializes it. */
function ticket(slug: string, id: string, title: string, facts: Row = {}): Row {
  return {
    session: "Ann",
    body: "",
    branch: null,
    closed: null,
    created: "2026-11-27T08:00:00Z",
    home: null,
    id,
    level: "NONE",
    pane: null,
    repo: null,
    slug,
    tab: null,
    title,
    worktree: null,
    project: null,
    follows: null,
    links: [],
    ...facts,
  };
}

const FOOTPRINT = ticket(
  "process-footprint",
  "BI",
  "Footprint analysis: rank each repo's commands",
);
const FOOTPRINT_PR = { number: 599, url: "https://github.com/o/r/pull/599" };
/** A link of the ticket, as `crates/overlord/src/swarm/links.rs` serializes it; `pr` null for a pending one. */
function link(id: number, pr: number | null): Row {
  return {
    link: id,
    repo: "o/r",
    base: "main",
    branch: `feat/x-${id}`,
    pr,
    url: pr === null ? null : `https://github.com/o/r/pull/${pr}`,
    state: pr === null ? "pending" : "open",
    merge_sha: null,
    slot: null,
    slot_state: null,
    self_review: null,
    checks: { head: null, pass: 0, pending: 0, fail: [], ignored: 0, runs: [] },
  };
}
/** Its newest link with a pull request is #599; an older one and a newer pending one do not count. */
const FOOTPRINT_OPEN = { ...FOOTPRINT, links: [link(1, 598), link(3, 599), link(4, null)] };
const FOOTPRINT_CLOSED = { ...FOOTPRINT, closed: "2026-11-27T09:00:00Z" };
const WEDGED = ticket(
  "resume-wedged-agent",
  "BK",
  "A paused-then-resumed agent ignores its prompts",
);

function snapshot(subjects: readonly Row[]): Snapshot {
  return { ...fixture, table: { ...fixture.table, subjects } } as unknown as Snapshot;
}

/** The tickets as the panel reads them out of a snapshot. */
function subjects(rows: readonly Row[]): TableTicket[] {
  return snapshot(rows).table.subjects ?? [];
}

const UPGRADE: UpgradeStatus = {
  check_error: null,
  checked_ts: 1_800_000_000,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installs_now: true,
  log_tail: null,
  installed: INSTALLED,
  installed_commit: null,
  installed_why: null,
  last_requested_ts: null,
  latest: LATEST,
  notes_url: null,
  outcome: null,
  requested_ts: null,
  state: "available",
  target: LATEST,
  workspace: PROJECT,
};

/** The card in a chat page of `PROJECT`, its facts held in the query cache, never fetched. */
function renderCard(card: Card, snap: Snapshot, upgrade: UpgradeStatus): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Number.POSITIVE_INFINITY } },
  });
  client.setQueryData(snapshotQuery(PROJECT).queryKey, snap);
  client.setQueryData(upgradeQuery.queryKey, upgrade);
  const root = createRootRoute();
  const page = createRoute({
    component: () => <TicketCard card={card} project={PROJECT} />,
    getParentRoute: () => root,
    path: "/",
  });
  const tasks = createRoute({ getParentRoute: () => root, path: "/tasks" });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [`/?project=${encodeURIComponent(PROJECT)}`] }),
    routeTree: root.addChildren([page, tasks]),
  });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return client;
}

describe("a ticket card", () => {
  it("ready: its pull request open and linked, the ticket's chip to its panel", async () => {
    renderCard(
      { kind: "ready", slugs: ["process-footprint"] },
      snapshot([FOOTPRINT_OPEN]),
      UPGRADE,
    );
    const card = await screen.findByRole("region", { name: "Task BI" });
    expect(within(card).getByText("Pull request open")).toBeTruthy();
    expect(within(card).getByRole("link", { name: /#599/u }).getAttribute("href")).toBe(
      FOOTPRINT_PR.url,
    );
    const chip = within(card).getByRole("link", { name: /Footprint analysis.*#BI/u });
    expect(new URL(chip.getAttribute("href") ?? "", "http://x").searchParams.get("task")).toBe(
      "process-footprint",
    );
  });

  it("follows the facts: the ready card shows the ticket closed once it is", async () => {
    const client = renderCard(
      { kind: "ready", slugs: ["process-footprint"] },
      snapshot([FOOTPRINT_OPEN]),
      UPGRADE,
    );
    const card = await screen.findByRole("region", { name: "Task BI" });
    expect(within(card).getByText("Pull request open")).toBeTruthy();

    act(() => {
      client.setQueryData(snapshotQuery(PROJECT).queryKey, snapshot([FOOTPRINT_CLOSED]));
    });
    // The query cache notifies on its next tick: wait for the redraw.
    expect(await within(card).findByText("Closed")).toBeTruthy();
    expect(within(card).queryByRole("link", { name: /#599/u })).toBeNull();
  });

  it("an open ticket with no pull request yet says so", async () => {
    renderCard({ kind: "merged", slugs: ["resume-wedged-agent"] }, snapshot([WEDGED]), UPGRADE);
    const card = await screen.findByRole("region", { name: "Task BK" });
    expect(within(card).getByText("No pull request yet")).toBeTruthy();
    expect(within(card).queryByRole("link", { name: /#\d/u })).toBeNull();
  });

  it("a slug the workspace does not have draws an unknown ticket, never a guess", async () => {
    renderCard({ kind: "live", slugs: ["process-footprnt"] }, snapshot([FOOTPRINT]), UPGRADE);
    const card = await screen.findByRole("region", { name: "Task process-footprnt" });
    expect(within(card).getByText("Unknown task")).toBeTruthy();
  });
});

describe("an upgrade card", () => {
  const slugs = ["process-footprint", "resume-wedged-agent"];

  it("lists the tickets, open or closed, installed → release, and offers Upgrade…", async () => {
    renderCard({ kind: "upgrade", slugs }, snapshot([FOOTPRINT_CLOSED, WEDGED]), UPGRADE);
    const card = await screen.findByRole("region", { name: "Upgrade" });
    expect(within(card).getByText("Waiting for an upgrade")).toBeTruthy();
    expect(within(card).getByText("Installed 0.3.0 → release 0.4.0 · 2 tasks")).toBeTruthy();
    expect(within(card).getAllByLabelText("Closed")).toHaveLength(1);
    expect(within(card).getAllByLabelText("Open")).toHaveLength(1);
    expect(within(card).getAllByRole("button", { name: "Upgrade…" }).length).toBeGreaterThan(0);
  });

  it("follows the upgrade: running, then upgraded and no button", async () => {
    const client = renderCard(
      { kind: "upgrade", slugs },
      snapshot([FOOTPRINT_CLOSED, WEDGED]),
      UPGRADE,
    );
    const card = await screen.findByRole("region", { name: "Upgrade" });
    act(() => {
      client.setQueryData(upgradeQuery.queryKey, {
        ...UPGRADE,
        requested_ts: 1_800_000_000,
        state: "running",
      });
    });
    expect(await within(card).findByText("Upgrading")).toBeTruthy();
    expect(within(card).queryByRole("button", { name: "Upgrade…" })).toBeNull();

    act(() => {
      client.setQueryData(upgradeQuery.queryKey, {
        ...UPGRADE,
        installed: LATEST,
        state: "current",
        target: null,
      });
    });
    expect(await within(card).findByText("Upgraded")).toBeTruthy();
    expect(within(card).getByText("Installed 0.4.0 · up to date")).toBeTruthy();
    expect(within(card).queryByRole("button", { name: "Upgrade…" })).toBeNull();
  });

  it("a failed upgrade says why and offers it again", () => {
    const view = upgradeView(
      slugs,
      subjects([FOOTPRINT_CLOSED, WEDGED]),
      { ...UPGRADE, outcome: "failed: build broke", state: "failed" },
      NO_VOCAB,
    );
    expect([view.badge, view.line, view.action]).toEqual(["failed", "to 0.4.0: build broke", true]);
  });

  it("says only how many tickets while the upgrade status is unread, with no action to take", () => {
    const view = upgradeView(slugs, subjects([FOOTPRINT_CLOSED, WEDGED]), null, NO_VOCAB);
    expect([view.badge, view.line, view.action]).toEqual(["upgrade", "2 tasks", false]);
  });

  it("says what is installed alone when an upgrade is available but names no release", () => {
    const view = upgradeView(
      slugs,
      subjects([FOOTPRINT_CLOSED, WEDGED]),
      { ...UPGRADE, target: null },
      NO_VOCAB,
    );
    expect([view.badge, view.line, view.action]).toEqual([
      "upgrade",
      "Installed 0.3.0 · 2 tasks",
      true,
    ]);
  });

  it("says since when a running upgrade was asked for, and says nothing of it when no time was kept", () => {
    const running = { ...UPGRADE, state: "running" } as const;
    const kept = upgradeView(
      slugs,
      subjects([WEDGED]),
      { ...running, requested_ts: 1_800_000_000 },
      NO_VOCAB,
    );
    expect(kept.badge).toBe("upgrading");
    expect(kept.line).toMatch(/^to 0\.4\.0 since .+: the app restarts when it is done$/u);
    expect(kept.action).toBe(false);
    const unkept = upgradeView(slugs, subjects([WEDGED]), running, NO_VOCAB);
    expect(unkept.line).toBe("to 0.4.0: the app restarts when it is done");
  });

  it("gives no reason for a failed upgrade whose outcome is not kept", () => {
    const failed = { ...UPGRADE, state: "failed" } as const;
    expect(upgradeView(slugs, subjects([WEDGED]), failed, NO_VOCAB).line).toBe("to 0.4.0: ");
  });
});
