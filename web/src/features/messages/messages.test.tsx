import type { TodoListed } from "@overlord/api/client/types.gen";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { MESSAGES_VIEW, MessagesPage } from "./MessagesPage";

/** 2027-01-15T08:00:00Z. */
const NOW = 1_800_000_000_000;
const NOW_S = NOW / 1000;

function todo(over: Partial<TodoListed> & Pick<TodoListed, "id" | "title">): TodoListed {
  return {
    band: "needs",
    channel: "slack",
    cited_ts: NOW_S - 3600,
    commitment: null,
    created_ts: NOW_S - 3000,
    due_ts: null,
    followups: [],
    level: "NONE",
    note: "",
    postponed_until: null,
    recorded_by: null,
    seen_ts: null,
    source: "slack",
    sources: [],
    state: "new",
    state_ts: NOW_S - 3000,
    subjects: [],
    text: "",
    unseen: false,
    ...over,
  };
}

const WAITING = [
  todo({
    cited_ts: NOW_S - 3 * 86_400,
    id: "old",
    sources: [
      {
        channel: "slack",
        chat: "#billing",
        msg_id: "m1",
        msg_ts: NOW_S - 3 * 86_400,
        permalink: "https://slack.example/p1",
        sender: "Anna",
      },
    ],
    text: "Anna: can you approve the refund?",
    title: "Approve the refund",
  }),
  todo({ cited_ts: NOW_S - 600, id: "new", title: "Reply to the school" }),
];
const HANDLED = [
  todo({
    band: "closed",
    cited_ts: NOW_S - 9 * 86_400,
    id: "done",
    state: "done",
    title: "Sent the invoice",
  }),
  todo({ band: "closed", id: "noise", state: "noise", title: "Newsletter" }),
];

function Harness({
  error = null,
  waiting = WAITING,
  total = WAITING.length,
}: {
  readonly error?: string | null;
  readonly waiting?: readonly TodoListed[];
  readonly total?: number;
}) {
  const [view, setView] = useState(MESSAGES_VIEW);
  return (
    <MessagesPage
      error={error}
      handled={HANDLED}
      hrefOf={() => "#"}
      now={NOW}
      onView={setView}
      open={vi.fn()}
      project="/test/workspace"
      view={view}
      waiting={waiting}
      waitingTotal={total}
    />
  );
}

function renderPage(error: string | null = null, waiting = WAITING, total = WAITING.length) {
  window.localStorage.clear();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness error={error} total={total} waiting={waiting} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

describe("the Messages page", () => {
  it("lists what waits on a reply oldest first, each with its sender, thread and link, and folds the handled ones", async () => {
    renderPage();
    const old = await screen.findByText("Approve the refund");
    const fresh = screen.getByText("Reply to the school");
    expect(old.compareDocumentPosition(fresh) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const row = old.closest("tr");
    expect(row).not.toBeNull();
    expect(within(row as HTMLElement).getByText("Anna · #billing")).toBeTruthy();
    expect(within(row as HTMLElement).getByText("can you approve the refund?")).toBeTruthy();
    expect(
      within(row as HTMLElement)
        .getByRole("link", { name: /Open “Approve the refund” in Slack/u })
        .getAttribute("href"),
    ).toBe("https://slack.example/p1");
    const groups = screen.getAllByRole("button", { name: /To answer|Answered|Ignored/u });
    expect(groups.map((g) => g.textContent?.match(/To answer|Answered|Ignored/u)?.[0])).toEqual([
      "To answer",
      "Answered",
      "Ignored",
    ]);
    expect(screen.queryByText("Sent the invoice")).toBeNull();
    expect(screen.queryByText("Newsletter")).toBeNull();
  });

  it("says why the read failed, and not also that nothing waits", async () => {
    renderPage("Vigie did not answer", [], 0);
    expect((await screen.findByRole("alert")).textContent).toContain("Vigie did not answer");
    expect(screen.queryByText("No message to answer")).toBeNull();
  });

  it("says how many open messages it left unread past its limit", async () => {
    renderPage(null, WAITING, 250);
    expect(await screen.findByText(/Showing the 2 oldest of 250 open messages/u)).toBeTruthy();
  });
});
