import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { postFailure, postNotice } from "@/lib/notify";
import { stubMatchMedia } from "@/test/matchMedia";
import { Centre } from "./Centre";

const PROJECT = "/test/workspace";

beforeEach(() => {
  stubMatchMedia(false);
  serve({ "GET /api/snapshot": () => ({ ...fixture, asks: [] }) });
});

function renderCentre() {
  const root = createRootRoute({ component: () => <Centre project={PROJECT} /> });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

const fyi = (session: string, ticket: string | undefined, title: string) =>
  postNotice({
    area: "Pull requests",
    cause: "agent",
    kind: "info",
    session,
    title,
    ...(ticket === undefined ? {} : { ticket }),
  });

describe("the notification centre", () => {
  it("says it is all caught up while nothing waits", async () => {
    renderCentre();
    expect(await screen.findByText("All caught up")).toBeTruthy();
  });

  it("groups what arrived by session and ticket, with a count, newest group first", async () => {
    renderCentre();
    act(() => {
      fyi("FlimsyFranklin", "composer", "Opened PR #1204");
      fyi("FlimsyFranklin", "composer", "Merged PR #1204");
      fyi("PuzzledCarson", "notifications", "Opened PR #1139");
      postFailure("Couldn't sign out", "", { area: "Account", cause: "system" });
    });
    const franklin = await screen.findByRole("region", { name: "FlimsyFranklin · composer" });
    expect(within(franklin).getAllByRole("listitem")).toHaveLength(2);
    expect(within(franklin).getByText("2")).toBeTruthy();
    expect(screen.getByRole("region", { name: "PuzzledCarson · notifications" })).toBeTruthy();
    // What belongs to no session is the app's own.
    expect(screen.getByRole("region", { name: "Overlord" })).toBeTruthy();
  });

  it("keeps a row's kind in words for a screen reader and marks it read once pointed at", async () => {
    renderCentre();
    act(() => void fyi("FlimsyFranklin", undefined, "Opened PR #1204"));
    const row = (await screen.findByText("Opened PR #1204")).closest("li") as HTMLElement;
    expect(row.getAttribute("data-unread")).toBe("");
    expect(within(row).getByText(/Info, unread/u)).toBeTruthy();
    await userEvent.hover(row);
    expect(row.getAttribute("data-unread")).toBeNull();
  });

  it("filters to Unread and to what needs the owner, and marks everything read", async () => {
    renderCentre();
    act(() => {
      fyi("FlimsyFranklin", undefined, "Opened PR #1204");
      postFailure("Background job failed", "", { area: "App", cause: "system" });
    });
    await userEvent.click(await screen.findByRole("button", { name: "Needs you" }));
    expect(screen.queryByText("Opened PR #1204")).toBeNull();
    expect(screen.getByText("Background job failed")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Unread" }));
    expect(screen.getByText("Opened PR #1204")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Mark all read" }));
    expect(screen.queryByText("Opened PR #1204")).toBeNull();
    expect(screen.getByText("All caught up")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "All" }));
    expect(screen.getByText("Opened PR #1204")).toBeTruthy();
  });

  it("lists a decision under Needs you, above the groups, with its buttons", async () => {
    const answers: string[] = [];
    renderCentre();
    act(() => {
      fyi("FlimsyFranklin", undefined, "Opened PR #1204");
      postNotice({
        action: { label: "Delete", run: () => answers.push("delete") },
        area: "Ask",
        cause: "agent",
        kind: "decision",
        session: "PuzzledCarson",
        title: "Delete 14 stale worktrees?",
      });
    });
    const heading = await screen.findByRole("heading", { name: "Needs you" });
    expect(heading.compareDocumentPosition(screen.getByText("Opened PR #1204"))).toBe(
      Node.DOCUMENT_POSITION_FOLLOWING,
    );
    await userEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(answers).toEqual(["delete"]);
    expect(screen.queryByText("Delete 14 stale worktrees?")).toBeNull();
  });

  it("lists the open asks from the snapshot as the home does, each only pointing at its Questions row", async () => {
    serve({
      "GET /api/snapshot": () => fixture,
      "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
    });
    renderCentre();
    expect(await screen.findByRole("heading", { name: "Needs you" })).toBeTruthy();
    expect(await screen.findByRole("button", { name: "Open Ann's ask" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Answer/u })).toBeNull();
  });
});
