import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
import { lastNotice } from "@/test/notices";
import { QuestionsButton } from "./QuestionsButton";
import { openQuestionsAt, setQuestionsOpen } from "./questionsMenu";

const PROJECT = "/test/workspace";

const DEPLOY_FORM =
  "<form><p>Billing v2 is merged. Deploy it to production now?</p>" +
  '<fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label>' +
  '<label><input type="radio" name="go" value="tonight"> Tonight, after 22:00</label></fieldset></form>';
const KEY_FORM =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

const HOUR = 3_600_000;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString();

/** Ann's one-tap ask (fixture), the main session's deploy ask two hours old, and its key ask two days old. */
const ASKING = {
  ...fixture,
  asks: [
    ...fixture.asks,
    {
      call: null,
      created: iso(2 * HOUR),
      html: DEPLOY_FORM,
      id: 2,
      session: "Lead",
      slug: null,
      urgent: null,
    },
    {
      call: null,
      created: iso(48 * HOUR),
      html: KEY_FORM,
      id: 3,
      session: "Lead",
      slug: null,
      urgent: null,
    },
  ],
};

const approval = (id: number, requester: string) => ({
  argv: ["merge", "admin", "ask", "--repo", "o/r", "--pr", "7"],
  decided: null,
  id,
  requested: iso(HOUR),
  requester,
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge is the user's yes",
  workspace: PROJECT,
});

let snapshot: unknown = ASKING;
let approvals: unknown[] = [];
let calls: Call[] = [];

afterEach(() => act(() => setQuestionsOpen(false)));

beforeEach(() => {
  window.localStorage.clear();
  snapshot = ASKING;
  approvals = [];
  calls = serve({
    "GET /api/approvals": () => ({ approvals }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": () => snapshot,
    "POST /api/approvals/:id": ({ params }) => ({ id: Number(params.id), state: "approved" }),
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
  });
});

function renderButton() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <QuestionsButton />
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
  await userEvent.click(await screen.findByRole("button", { name: /waiting on you$/u }));
  return await screen.findByRole("dialog", { name: "Questions" });
}

describe("the Questions button", () => {
  it("counts every session's open asks in the warn tone and names the count with the vocabulary's word", async () => {
    renderButton();
    const button = await screen.findByRole("button", { name: "3 asks waiting on you" });
    expect(button.className).toMatch(/\btext-warn\b/u);
    expect(button.textContent).toBe("3");
  });

  it("counts the approvals still waiting with the asks, and says items", async () => {
    approvals = [approval(7, "Ann")];
    renderButton();
    expect(await screen.findByRole("button", { name: "4 items waiting on you" })).toBeTruthy();
  });

  it("stays quiet with no count while nothing waits", async () => {
    snapshot = { ...fixture, asks: [] };
    renderButton();
    const button = await screen.findByRole("button", { name: "Questions" });
    expect(button.className).not.toMatch(/\btext-warn\b/u);
    expect(button.textContent).toBe("");
  });

  it("says in one line that nothing waits when opened empty", async () => {
    snapshot = { ...fixture, asks: [] };
    renderButton();
    await userEvent.click(await screen.findByRole("button", { name: "Questions" }));
    expect(await screen.findByText("Nothing waits on you.")).toBeTruthy();
  });
});

describe("the Questions list", () => {
  it("lists the main session's asks first, each oldest first, then the approvals, with each question in prose only", async () => {
    approvals = [approval(7, "Ann")];
    renderButton();
    const list = await openList();
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((r) => r.querySelector("p")?.textContent)).toEqual([
      "Stripe's test key expired. Paste the new one?",
      "Billing v2 is merged. Deploy it to production now?",
      "Ship it?",
      "Run merge admin ask for you?",
    ]);
    expect(rows[0]?.textContent).toMatch(/^Lead/u);
    expect(rows[2]?.textContent).toMatch(/^Ann/u);
  });

  it("turns a question's age warn and semibold past a day only", async () => {
    renderButton();
    const list = await openList();
    const age = (row: number) =>
      within(within(list).getAllByRole("listitem")[row] as HTMLElement).getByText(/ago$/u);
    expect(age(0)?.className).toMatch(/text-warn/u);
    expect(age(0)?.className).toMatch(/font-semibold/u);
    expect(age(1)?.className).not.toMatch(/text-warn/u);
  });

  it("draws a red bar and the reason on an urgent ask, an amber bar past a day, and red wins", async () => {
    snapshot = {
      ...ASKING,
      asks: ASKING.asks.map((a) =>
        a.id === 3 ? { ...a, slug: "billing-v2", urgent: "The key expires at noon." } : a,
      ),
    };
    renderButton();
    const list = await openList();
    const rows = within(list).getAllByRole("listitem");
    // Row 0 is the two-day-old urgent ask: stale and urgent, so red.
    expect(rows[0]?.getAttribute("data-bar")).toBe("danger");
    expect(rows[0]?.textContent).toContain("Urgent: The key expires at noon.");
    expect(rows[1]?.getAttribute("data-bar")).toBeNull();
  });

  it("draws the amber bar on a stale ask that is not urgent", async () => {
    renderButton();
    const list = await openList();
    expect(within(list).getAllByRole("listitem")[0]?.getAttribute("data-bar")).toBe("warn");
  });

  it("names the worker and its ticket in the asker line", async () => {
    snapshot = {
      ...ASKING,
      asks: ASKING.asks.map((a) => (a.id === 1 ? { ...a, slug: "fix-login" } : a)),
    };
    renderButton();
    const list = await openList();
    expect(within(list).getByText("Ann · fix-login")).toBeTruthy();
  });

  it("answers a plain choice in one tap", async () => {
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: /^Now: /u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { go: "now" } },
        path: "/api/asks/2/answer",
      }),
    );
  });

  it("says beside its choices why a one-tap answer was refused, without a toast", async () => {
    serve({
      "GET /api/approvals": () => ({ approvals: [] }),
      "GET /api/node-approvals": () => ({ approvals: [] }),
      "GET /api/snapshot": () => snapshot,
      "POST /api/asks/:id/answer": () =>
        Response.json({ error: "Lead's session is gone" }, { status: 409 }),
    });
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: /^Now: /u }));
    expect((await within(list).findByRole("alert")).textContent).toMatch(/^Couldn't send “Now”: /u);
    expect(lastNotice()?.kind).not.toBe("error");
  });

  it("answers a form in its row, with Send and Decline, and opens no dialog and no second Answer", async () => {
    renderButton();
    const list = await openList();
    const row = within(list).getAllByRole("listitem")[0] as HTMLElement;
    expect(within(row).queryByRole("button", { name: /^Answer/u })).toBeNull();
    expect(within(row).getByRole("button", { name: "Decline to answer…" })).toBeTruthy();
    await userEvent.type(within(row).getByRole("textbox", { name: /key/iu }), "sk_test_1");
    await userEvent.click(within(row).getByRole("button", { name: "Send" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { key: "sk_test_1" } },
        path: "/api/asks/3/answer",
      }),
    );
    expect(screen.queryByRole("dialog", { name: /^Answer/u })).toBeNull();
  });

  it("opens at the ask a pop-up, the centre or a task points at, its row scrolled to and focused", async () => {
    renderButton();
    await screen.findByRole("button", { name: /waiting on you$/u });
    act(() => openQuestionsAt(3));
    const list = await screen.findByRole("dialog", { name: "Questions" });
    const row = within(list).getAllByRole("listitem")[0] as HTMLElement;
    expect(row.hasAttribute("data-pointed")).toBe(true);
    await waitFor(() => expect(document.activeElement).toBe(within(row).getByRole("textbox")));
    act(() => setQuestionsOpen(false));
  });

  it("approves an approval from its row", async () => {
    approvals = [approval(7, "Ann")];
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: /^Approve: /u }));
    await waitFor(() =>
      expect(calls.find((c) => c.path === "/api/approvals/7")).toMatchObject({
        body: { decision: "approve" },
        method: "POST",
      }),
    );
  });

  it("offers Cite on every row", async () => {
    approvals = [approval(7, "Ann")];
    renderButton();
    const list = await openList();
    expect(within(list).getAllByRole("button", { name: /^Cite/u })).toHaveLength(4);
  });

  it("answers a card with buttons in place: its body in a script-only frame, its buttons by emphasis, a tap sends the action", async () => {
    const card = {
      actions: [
        { danger: false, default: true, id: "install", label: "Install" },
        { danger: false, default: false, id: "revise", label: "Revise" },
        { danger: true, default: false, id: "drop", label: "Drop it" },
      ],
      body: "<p>Tasks panel</p><button>Fake install</button>",
      id: "tasks-panel",
      title: "Tasks panel v2",
    };
    snapshot = {
      ...fixture,
      asks: [
        {
          slug: null,
          urgent: null,
          call: "toolu_9",
          card,
          created: iso(HOUR),
          html: "<form></form>",
          id: 9,
          session: "Lead",
        },
      ],
    };
    renderButton();
    const list = await openList();
    const row = within(list).getByRole("listitem");
    expect(within(row).getByRole("heading", { name: "Tasks panel v2" })).toBeTruthy();
    expect(row.querySelector("iframe")?.getAttribute("sandbox")).toBe("allow-scripts");
    expect(row.querySelector("iframe")?.getAttribute("title")).toBe("Tasks panel v2");
    expect(row.querySelector("section")?.getAttribute("aria-label")).toBe("Card: Tasks panel v2");
    expect(within(row).queryByText("Fake install")).toBeNull();
    expect(within(row).getByRole("button", { name: /^Install: /u }).className).toMatch(
      /\bbg-primary\b/u,
    );
    expect(within(row).getByRole("button", { name: /^Drop it: /u }).className).toMatch(
      /\btext-destructive\b/u,
    );
    expect(within(row).queryByRole("button", { name: /^Answer/u })).toBeNull();
    await userEvent.type(within(row).getByRole("textbox", { name: /^Note/u }), "  soon ");
    await userEvent.click(within(row).getByRole("button", { name: /^Revise: /u }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { data: { action: "revise", note: "soon" }, lines: "Revise" },
        path: "/api/asks/9/answer",
      }),
    );
  });

  it("declines a card from its row, ending the ask", async () => {
    snapshot = {
      ...fixture,
      asks: [
        {
          slug: null,
          urgent: null,
          call: "toolu_9",
          card: {
            actions: [
              { danger: false, default: true, id: "go", label: "Go" },
              { danger: false, default: false, id: "no", label: "No" },
            ],
            id: "c",
            title: "Go?",
          },
          created: iso(HOUR),
          html: "<form></form>",
          id: 9,
          session: "Lead",
        },
      ],
    };
    renderButton();
    const list = await openList();
    await userEvent.click(within(list).getByRole("button", { name: "Decline to answer…" }));
    await userEvent.click(within(list).getByRole("button", { name: "Decline" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { cancelled: true },
        path: "/api/asks/9/answer",
      }),
    );
  });

  it("has no ×: a question is dismissed only by Decline", async () => {
    renderButton();
    const list = await openList();
    expect(within(list).queryByRole("button", { name: /^Dismiss/u })).toBeNull();
  });
});
