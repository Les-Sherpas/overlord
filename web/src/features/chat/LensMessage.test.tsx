import type { TranscriptEntry } from "@overlord/api/events";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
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
import { lensDocumentOf } from "@/test/lensFrame";
import { LensMessage } from "./LensMessage";

const PROJECT = "/test/workspace";

const ACTIONS = [
  { danger: false, default: true, id: "ship", label: "Ship it" },
  { danger: true, default: false, id: "drop", label: "Drop it" },
];

const lensRead = (state: "open" | "answered" | "cancelled", choice: string | null = null) => ({
  actions: ACTIONS,
  ask: { choice, id: "release", note: null, row: 12, state },
  html: "<p>Ready to ship</p>",
  id: "release",
  placement: "chat",
  script: null,
  session: "Ann",
  set_by: "Ann",
  set_ts: 1,
  created_ts: 1,
  template: null,
  title: "Ship the release?",
});

const entry = (call: string): TranscriptEntry & { lens: { id: string; title: string } } => ({
  at: 1_000,
  call: { id: call, name: "mcp__overlord_lens_set" },
  id: call,
  key: `assistant:${call}`,
  lens: { id: "release", title: "Ship the release?" },
  role: "lens",
  text: "Ship the release?",
  ts: null,
});

let read: () => unknown = () => lensRead("open");
let calls: Call[] = [];

beforeEach(() => {
  window.localStorage.clear();
  read = () => lensRead("open");
  calls = serve({
    "GET /api/snapshot": () => snapshotFixture,
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/egress": () => ({ hosts: [], secrets: [] }),
    "GET /api/lenses/:id": () => read(),
    "GET /api/message-pins": () => [],
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "POST /api/asks/:id/answer": () => ({ ok: true }),
  });
});

function renderLens(revised = false) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <LensMessage entry={entry("c1")} project={PROJECT} revised={revised} session="Ann" />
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

describe("a lens in the chat", () => {
  it("draws the lens live: its title as a heading line and its HTML in the sandboxed frame", async () => {
    renderLens();
    const article = await screen.findByRole("article", { name: "Lens: Ship the release?" });
    const frame = await waitFor(() => {
      const found = article.querySelector("iframe");
      expect(found).not.toBeNull();
      return found as HTMLIFrameElement;
    });
    expect(within(article).getByRole("heading", { name: "Ship the release?" })).toBeTruthy();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(lensDocumentOf(frame)).toContain("<p>Ready to ship</p>");
    expect(
      calls.some((c) => c.path === "/api/lenses/release" && c.query["project"] === PROJECT),
    ).toBe(true);
  });

  it("answers the ask with the clicked action through the ask answer route", async () => {
    renderLens();
    const ship = await screen.findByRole("button", { name: "Ship it" });
    expect(ship.className).toMatch(/\bbg-primary\b/u);
    expect(screen.getByRole("button", { name: "Drop it" }).className).toMatch(
      /\btext-destructive\b/u,
    );
    await userEvent.click(ship);
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { action: "ship" }, lines: "Ship it" },
        path: "/api/asks/12/answer",
      }),
    );
  });

  it("disables the buttons once the ask is answered and says what was chosen", async () => {
    read = () => lensRead("answered", "drop");
    renderLens();
    const drop = await screen.findByRole("button", { name: "Drop it" });
    expect((drop as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Ship it" }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(screen.getByText('You chose "Drop it"')).toBeTruthy();
  });

  it("marks an entry a newer one of the same id replaced, and draws no frame or buttons for it", async () => {
    renderLens(true);
    expect(await screen.findByText("Replaced")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Ship it" })).toBeNull();
    expect(document.querySelector("iframe")).toBeNull();
  });

  it("says so when the lens was removed", async () => {
    read = () => Response.json({ error: "no such lens" }, { status: 404 });
    renderLens();
    expect(await screen.findByText("Lens removed")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Ship the release?" })).toBeTruthy();
    expect(document.querySelector("iframe")).toBeNull();
  });
});
