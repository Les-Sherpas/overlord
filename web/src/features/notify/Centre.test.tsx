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
import { beforeEach, describe, expect, it, vi } from "vitest";
import { notifications, postFailure, postNotice } from "@/lib/notify";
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

  it("marks a hovered unread row read but keeps Retry available", async () => {
    const user = userEvent.setup();
    const retry = vi.fn();
    renderCentre();
    act(() => {
      postFailure("Upload failed", "", {
        action: { label: "Retry upload", run: retry },
        area: "Files",
        cause: "system",
      });
    });
    await user.click(await screen.findByRole("button", { name: "Unread" }));
    const retryButton = screen.getByRole("button", { name: "Retry upload" });
    await user.hover(retryButton);
    expect(screen.queryByText("Failed, unread:")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Retry upload" }));
    expect(retry).toHaveBeenCalledOnce();
    await user.hover(screen.getByRole("button", { name: "Mark all read" }));
    // Focus still holds the row until the owner leaves it with the keyboard too.
    expect(screen.getByRole("button", { name: "Retry upload" })).toBe(document.activeElement);
    await user.tab();
    expect(screen.queryByRole("button", { name: "Retry upload" })).toBeNull();
  });

  it("does not mistake a touch press for hover before Retry is activated", async () => {
    const user = userEvent.setup();
    const retry = vi.fn();
    renderCentre();
    act(() => {
      postFailure("Upload failed", "", {
        action: { label: "Retry upload", run: retry },
        area: "Files",
        cause: "system",
      });
    });
    await user.click(await screen.findByRole("button", { name: "Unread" }));
    const target = screen.getByRole("button", { name: "Retry upload" });
    await user.pointer({ keys: "[TouchA>]", target });
    expect(screen.getByText("Failed, unread:")).toBeTruthy();
    await user.pointer("[/TouchA]");
    expect(retry).toHaveBeenCalledOnce();
  });

  it.each(["touch", "keyboard"] as const)(
    "marks only the chosen plain notice read by %s, not by tapping its text or focusing its control",
    async (input) => {
      const user = userEvent.setup();
      renderCentre();
      act(() => {
        fyi("FlimsyFranklin", undefined, "Opened PR #1204");
        fyi("FlimsyFranklin", undefined, "Merged PR #1203");
      });

      const unread = await screen.findByRole("button", { name: "Unread" });
      await user.click(unread);
      const markRead = screen.getByRole("button", { name: "Mark as read: Merged PR #1203" });
      const title = screen.getByText("Merged PR #1203");
      await user.pointer({ keys: "[TouchA]", target: title });
      expect(title.closest("li")?.contains(document.activeElement)).toBe(false);
      expect(screen.getAllByText(/Info, unread/u)).toHaveLength(2);

      if (input === "touch") {
        await user.pointer({ keys: "[TouchA>]", target: markRead });
        expect(screen.getAllByText(/Info, unread/u)).toHaveLength(2);
        await user.pointer("[/TouchA]");
      } else {
        await user.click(unread);
        await user.tab();
        await user.tab();
        await user.tab();
        expect(document.activeElement).toBe(markRead);
        expect(screen.getAllByText(/Info, unread/u)).toHaveLength(2);
        await user.keyboard("{Enter}");
      }

      expect(screen.queryByText("Merged PR #1203")).toBeNull();
      if (input === "touch") expect(document.activeElement).not.toBe(unread);
      expect(screen.getByRole("button", { name: "Mark as read: Opened PR #1204" })).toBeTruthy();
      await user.click(screen.getByRole("button", { name: "All" }));
      expect(screen.getByText("Merged PR #1203")).toBeTruthy();
      expect(screen.queryByRole("button", { name: "Mark as read: Merged PR #1203" })).toBeNull();
    },
  );

  it.each([
    { filter: "All", key: "{Enter}", rowRemains: true },
    { filter: "Unread", key: " ", rowRemains: false },
  ])(
    "returns keyboard focus to $filter when marking a plain notice read",
    async ({ filter, key, rowRemains }) => {
      const user = userEvent.setup();
      renderCentre();
      act(() => void fyi("FlimsyFranklin", undefined, "Opened PR #1204"));
      const selectedFilter = await screen.findByRole("button", { name: filter });
      await user.tab();
      if (filter === "Unread") {
        await user.tab();
        await user.keyboard("{Enter}");
      }
      expect(document.activeElement).toBe(selectedFilter);
      if (filter === "All") await user.tab();
      await user.tab();
      await user.tab();
      await user.tab();

      const markRead = screen.getByRole("button", { name: "Mark as read: Opened PR #1204" });
      expect(document.activeElement).toBe(markRead);
      await user.keyboard(key);
      expect(markRead.isConnected).toBe(false);
      expect(screen.queryByText("Opened PR #1204") !== null).toBe(rowRemains);
      expect(document.activeElement).toBe(selectedFilter);
    },
  );

  it("does not restore focus when an external update removes a focused mark-as-read control", async () => {
    const user = userEvent.setup();
    renderCentre();
    act(() => void fyi("FlimsyFranklin", undefined, "Opened PR #1204"));
    const markRead = await screen.findByRole("button", { name: "Mark as read: Opened PR #1204" });
    for (let i = 0; i < 5; i++) await user.tab();
    expect(document.activeElement).toBe(markRead);
    act(() => notifications.markAllRead());
    expect(markRead.isConnected).toBe(false);
    expect(document.activeElement).toBe(document.body);
  });

  it("keeps a row in Needs you while tabbing between its Details and Retry", async () => {
    const user = userEvent.setup();
    const retry = vi.fn();
    renderCentre();
    act(() => {
      postNotice({
        action: { label: "Retry upload", run: retry },
        area: "Files",
        cause: "system",
        details: "Synthetic request refused",
        kind: "error",
        title: "Upload failed",
      });
    });
    await user.click(await screen.findByRole("button", { name: "Needs you" }));
    await user.tab();
    await user.tab();
    expect(document.activeElement).toBe(screen.getByText("Details"));
    expect(screen.queryByText("Failed, unread:")).toBeNull();
    // jsdom also tabs through the closed disclosure's Copy button.
    await user.tab();
    await user.tab();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Retry upload" }));
    await user.keyboard("{Enter}");
    expect(retry).toHaveBeenCalledOnce();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Retry upload" }));
    await user.tab();
    expect(screen.queryByText("Upload failed")).toBeNull();
  });

  it("drops a read row from Unread when the age boundary detaches its focused control", async () => {
    vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
    vi.setSystemTime(new Date("2026-01-01T12:00:00Z"));
    const user = userEvent.setup();
    const view = renderCentre();
    try {
      act(() => {
        postFailure("Upload failed", "", {
          action: { label: "Retry upload", run: vi.fn() },
          area: "Files",
          cause: "system",
        });
      });
      await user.click(await screen.findByRole("button", { name: "Unread" }));
      await user.tab();
      await user.tab();
      await user.tab();
      const retry = screen.getByRole("button", { name: "Retry upload" });
      expect(document.activeElement).toBe(retry);
      expect(screen.queryByText("Failed, unread:")).toBeNull();

      // The display clock rounds forward to the next ten-second step.
      act(() => vi.advanceTimersByTime(589_999));
      expect(screen.getByText("Last 10 minutes")).toBeTruthy();
      expect(document.activeElement).toBe(retry);

      act(() => vi.advanceTimersByTime(1));
      expect(retry.isConnected).toBe(false);
      expect(screen.queryByRole("button", { name: "Retry upload" })).toBeNull();
      expect(screen.getByText("All caught up")).toBeTruthy();

      await user.click(screen.getByRole("button", { name: "All" }));
      expect(screen.getByText("Earlier")).toBeTruthy();
      expect(screen.getByRole("button", { name: "Retry upload" })).toBeTruthy();
    } finally {
      view.unmount();
      vi.useRealTimers();
    }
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
