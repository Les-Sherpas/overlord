import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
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
import { DockProvider } from "@/features/dock/DockProvider";
import { TicketFromMessageButton, titleOf } from "./TicketFromMessage";

const PROJECT = "/test/workspace";
const TEXT = "Fold the guard into one pass.\n\nIt reads twice now.";

const TICKET = {
  id: "7",
  slug: "fold-the-guard",
  title: "Fold",
  body: "",
  session: "Zed",
  pane: null,
  home: null,
  tab: null,
  level: "NONE",
  repo: null,
  worktree: null,
  project: null,
  follows: null,
  branch: null,
  created: "2027-01-15T08:00:00Z",
  closed: null,
};

let calls: Call[] = [];
let refusal: string | null = null;

beforeEach(() => {
  window.localStorage.clear();
  refusal = null;
  calls = serve({
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "POST /api/sessions/:id/ticket-from-message": () =>
      refusal === null
        ? { session: "Zed", started: true, subject: TICKET }
        : Response.json({ error: refusal }, { status: 409 }),
  });
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <TicketFromMessageButton
          at={1_800_000_000_000}
          author="Ann"
          entryKey="assistant:7"
          session="Ann"
          text={TEXT}
        />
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
});

async function open() {
  await userEvent.click(await screen.findByRole("button", { name: "Spin off as task" }));
  return await screen.findByRole("dialog");
}

describe("Spin off as task", () => {
  it("cuts the title to the first line, at most 60 characters", () => {
    expect(titleOf(`\n  ${"x".repeat(90)}\nrest`)).toBe("x".repeat(60));
  });

  it("prefills the title from the message's first line and quotes the message", async () => {
    await open();
    expect(((await screen.findByLabelText("Title")) as HTMLInputElement).value).toBe(
      "Fold the guard into one pass.",
    );
    expect(screen.getByLabelText("Message").textContent).toBe(TEXT);
  });

  it("posts the entry key, the text and the title, then links the new ticket", async () => {
    await open();
    await userEvent.click(screen.getByRole("button", { name: "Start task" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: {
          author: "Ann",
          entry_key: "assistant:7",
          profile: "worker",
          said_ts: 1_800_000_000_000,
          text: TEXT,
          title: "Fold the guard into one pass.",
        },
        path: "/api/sessions/Ann/ticket-from-message",
        query: { project: PROJECT },
      }),
    );
    await userEvent.hover(await screen.findByRole("link", { name: /fold/iu }));
    expect((await screen.findByRole("tooltip")).textContent).toContain("fold-the-guard");
  });

  it("shows the daemon's refusal in the dialog", async () => {
    refusal = "a ticket needs a title";
    await open();
    await userEvent.click(screen.getByRole("button", { name: "Start task" }));
    expect((await screen.findByRole("alert")).textContent).toBe("a ticket needs a title");
  });
});
