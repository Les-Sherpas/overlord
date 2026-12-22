import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { askEntryId, userApprovalEntryId } from "@overlord/core/dock/readers";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DockProvider, useDockReaders } from "@/features/dock/DockProvider";
import { ANSWER_HOLD_MS, resetHeldAnswers } from "@/features/readers/heldAnswers";
import { lastNotice } from "@/test/notices";
import { QuestionsTab } from "./QuestionsTab";

const PROJECT = "/test/workspace";
const HOUR = 3_600_000;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString();

const CHOICE =
  '<form><p>Keep the old route?</p><label><input type="radio" name="go" value="keep"> Keep</label><label><input type="radio" name="go" value="drop"> Remove</label></form>';
const NOTE =
  '<form><p>Which region for the index?</p><label>Region <input type="text" name="region" required></label></form>';
const DECK =
  '<form><h3>Triage these?</h3><booldeck><card name="t1"><p>Flaky one</p></card><card name="t2"><p>Flaky two</p></card></booldeck></form>';

const ask = (id: number, session: string, html: string, over: Record<string, unknown> = {}) => ({
  call: null,
  created: iso(HOUR),
  html,
  id,
  session,
  slug: null,
  urgent: null,
  ...over,
});

const ASKS = [
  ask(11, "Lead", CHOICE, { created: iso(2 * HOUR) }),
  ask(12, "Lead", CHOICE, { created: iso(3 * HOUR), urgent: "The window closes at 18:00." }),
  ask(13, "Ann", CHOICE, { created: iso(27 * HOUR) }),
  ask(14, "Ann", NOTE),
  ask(15, "Ivo", DECK),
];

const APPROVAL = {
  argv: ["merge", "admin", "ask", "--repo", "o/r", "--pr", "7"],
  decided: null,
  id: 4,
  requested: iso(HOUR),
  requester: "Cy",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge is the user's yes",
  workspace: PROJECT,
};

let snapshot: unknown;
let approvals: unknown[];
let calls: Call[];
let client: QueryClient;

/** The owner's press on the head button: opens the Questions tab once, at `at`'s reader or at the list. */
function Open({ at }: { readonly at: string | null }) {
  const { open } = useDockReaders();
  // biome-ignore lint/correctness/useExhaustiveDependencies: opens once, on mount.
  useEffect(() => open("questions", at), []);
  return null;
}

function renderTab(at: string | null = null) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <Open at={at} />
        <QuestionsTab />
      </DockProvider>
    ),
  });
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider
        router={createRouter({
          history: createMemoryHistory({ initialEntries: ["/"] }),
          routeTree: root,
        })}
      />
    </QueryClientProvider>,
  );
}

const user = () => userEvent.setup({ advanceTimers: vi.advanceTimersByTime });

async function passHold() {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS + 50);
  });
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  resetHeldAnswers();
  window.localStorage.clear();
  snapshot = { ...fixture, asks: ASKS };
  approvals = [APPROVAL];
  calls = serve({
    "GET /api/approvals": () => ({ approvals }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": () => snapshot,
    "POST /api/approvals/:id": ({ params }) => {
      approvals = [];
      return { id: Number(params.id), state: "approved" };
    },
    "POST /api/asks/:id/answer": ({ params }) => {
      snapshot = {
        ...(snapshot as typeof fixture),
        asks: (snapshot as typeof fixture).asks.filter((a) => a.id !== Number(params.id)),
      };
      return { id: Number(params.id), state: "answered" };
    },
  });
});

afterEach(() => {
  resetHeldAnswers();
  vi.useRealTimers();
});

describe("the Questions tab list", () => {
  it("groups the asks and the approvals, and counts them in the list head", async () => {
    renderTab();
    expect(await screen.findByText("5 asks · 1 approval")).toBeTruthy();
    expect(screen.getByText("ASKS")).toBeTruthy();
    expect(screen.getByText("APPROVALS")).toBeTruthy();
  });

  it("answers inline only a plain choice that is neither urgent nor stale, with the ask's own labels", async () => {
    renderTab();
    await screen.findByText("5 asks · 1 approval");
    // The two-hour-old plain choice has its buttons; the urgent one and the day-old one are opened to be answered.
    expect(screen.getAllByRole("button", { name: /^Keep: / })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: /^Remove: / })).toHaveLength(1);
    expect(screen.queryByRole("button", { name: /^Approve/u })).toBeNull();
  });

  it("holds an inline answer for 5 s with an Undo, sends it once the hold passes, and closes the row up", async () => {
    renderTab();
    await screen.findByText("5 asks · 1 approval");
    await user().click(screen.getByRole("button", { name: /^Keep: / }));
    expect(lastNotice()?.title).toBe("Sent");
    expect(lastNotice()?.undo?.ms).toBe(ANSWER_HOLD_MS);
    expect(screen.queryByRole("button", { name: /^Keep: / })).toBeNull();
    expect(calls.filter((c) => c.method === "POST")).toHaveLength(0);
    await passHold();
    const post = calls.find((c) => c.method === "POST");
    expect(post?.path).toBe("/api/asks/11/answer");
    expect(post?.body).toMatchObject({ data: { go: "keep" } });
  });

  it("brings the row back and sends nothing when the owner undoes the answer", async () => {
    renderTab();
    await screen.findByText("5 asks · 1 approval");
    await user().click(screen.getByRole("button", { name: /^Remove: / }));
    act(() => lastNotice()?.undo?.run());
    expect(await screen.findByRole("button", { name: /^Remove: / })).toBeTruthy();
    await passHold();
    expect(calls.filter((c) => c.method === "POST")).toHaveLength(0);
  });

  it("says a send that was refused on the row it brings back", async () => {
    serve({
      "GET /api/approvals": () => ({ approvals: [] }),
      "GET /api/node-approvals": () => ({ approvals: [] }),
      "GET /api/snapshot": () => snapshot,
      "POST /api/asks/:id/answer": () =>
        Response.json({ error: "ask 11 is answered" }, { status: 409 }),
    });
    renderTab();
    await screen.findByText("5 asks");
    await user().click(screen.getByRole("button", { name: /^Keep: / }));
    await passHold();
    expect(await screen.findByText(/Your answer didn't land/u)).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Keep: / })).toBeTruthy();
  });
});

describe("the Questions tab reader", () => {
  it("shows an urgent ask's reason in a box at the top of its reader", async () => {
    renderTab(askEntryId(12));
    const region = await screen.findByRole("region", { name: "Keep the old route?" });
    expect(within(region).getByText(/The window closes at 18:00/u)).toBeTruthy();
    expect(within(region).getByText("urgent")).toBeTruthy();
  });

  it("draws a stale ask's warn box and leaves its action bar without a primary button, on purpose", async () => {
    renderTab(askEntryId(13));
    const region = await screen.findByRole("region", { name: "Keep the old route?" });
    expect(
      within(region).getByText(/Asked 1 day 3 hours ago\. Ann may have moved on/u),
    ).toBeTruthy();
    expect(region.querySelector("[data-reader-primary]")).toBeNull();
    expect(within(region).getByRole("button", { name: "Keep" })).toBeTruthy();
  });

  it("marks Send as the primary button of a fresh form ask, and answers with the form's data after the hold", async () => {
    renderTab(askEntryId(14));
    const region = await screen.findByRole("region", { name: "Which region for the index?" });
    expect(region.querySelector("[data-reader-primary]")?.textContent).toMatch(/^Send/u);
    await user().type(within(region).getByRole("textbox", { name: /region/iu }), "eu-west");
    await user().click(within(region).getByRole("button", { name: /^Send/u }));
    expect(lastNotice()?.title).toBe("Sent");
    await passHold();
    expect(calls.find((c) => c.method === "POST")?.body).toMatchObject({
      data: { region: "eu-west" },
    });
  });

  it("counts a booldeck's answers over a bar, cards neutral, and says how many stay skipped", async () => {
    renderTab(askEntryId(15));
    const region = await screen.findByRole("region", { name: "Triage these?" });
    expect(within(region).getByText(/0 of 2 answered · 0 Yes · 0 No/u)).toBeTruthy();
    await user().click(within(region).getAllByRole("button", { name: "Yes" })[0] as HTMLElement);
    expect(
      within(region).getByText("1 of 2 answered · 1 Yes · 0 No · 1 skipped stay unanswered"),
    ).toBeTruthy();
  });

  it("draws a question ask as the native card, no frame, and answers with the template's data after the hold", async () => {
    snapshot = {
      ...fixture,
      asks: [
        ...ASKS,
        ask(16, "Lead", "<p>Ship 0.9.2?</p>", {
          call: "release",
          question: {
            context: ["Both reviews are in."],
            id: "release",
            recommendation: null,
            reversal: "revert the tag",
            sets_going: "0.9.2 goes out",
            template: "go",
            title: "Ship 0.9.2?",
          },
        }),
      ],
    };
    renderTab(askEntryId(16));
    const region = await screen.findByRole("region", { name: "Ship 0.9.2?" });
    expect(region.querySelector("iframe")).toBeNull();
    expect(within(region).getByText("Both reviews are in.")).toBeTruthy();
    await user().type(
      within(region).getByRole("textbox", { name: "Note (optional)" }),
      "after lunch",
    );
    await user().click(within(region).getByRole("button", { name: "Go" }));
    await passHold();
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      body: { data: { action: "go", note: "after lunch" } },
      path: "/api/asks/16/answer",
    });
  });

  it("says a question's kind in its row and answers a go in the row with the action alone", async () => {
    snapshot = {
      ...fixture,
      asks: [
        ask(17, "Lead", "<p>Ship 0.9.2?</p>", {
          call: "release",
          question: {
            context: [],
            id: "release",
            recommendation: null,
            reversal: "revert the tag",
            sets_going: "0.9.2 goes out",
            template: "go",
            title: "Ship 0.9.2?",
          },
        }),
      ],
    };
    renderTab();
    await user().click(await screen.findByRole("button", { name: /^Not now: / }));
    await passHold();
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      body: { data: { action: "hold" } },
      path: "/api/asks/17/answer",
    });
  });

  it("posts a held Go to the revision that was shown, never to its replacement", async () => {
    const release = (id: number, version: string) =>
      ask(id, "Lead", `<p>Ship ${version}?</p>`, {
        call: "release",
        question: {
          context: [],
          id: "release",
          recommendation: null,
          reversal: "revert the tag",
          sets_going: `${version} goes out`,
          template: "go",
          title: `Ship ${version}?`,
        },
      });
    snapshot = { ...fixture, asks: [release(17, "0.9.2")] };
    calls = serve({
      "GET /api/approvals": () => ({ approvals: [] }),
      "GET /api/node-approvals": () => ({ approvals: [] }),
      "GET /api/snapshot": () => snapshot,
      "POST /api/asks/:id/answer": ({ params }) =>
        params.id === "17"
          ? Response.json({ error: "ask 17 is superseded" }, { status: 409 })
          : { id: Number(params.id), state: "answered" },
    });

    renderTab();
    await user().click(await screen.findByRole("button", { name: /^Go: .*0\.9\.2/u }));
    expect(calls.filter((call) => call.method === "POST")).toHaveLength(0);

    snapshot = { ...fixture, asks: [release(18, "0.9.3")] };
    await act(() => client.invalidateQueries());
    await screen.findByRole("button", { name: /^Go: .*0\.9\.3/u });
    await passHold();
    expect(calls.filter((call) => call.method === "POST")).toMatchObject([
      { path: "/api/asks/17/answer", body: { data: { action: "go" } } },
    ]);
    expect(
      (screen.getByRole("button", { name: /^Go: .*0\.9\.3/u }) as HTMLButtonElement).disabled,
    ).toBe(false);
  });

  it("copies displayed argument boundaries and never treats egress wording as a command", async () => {
    const keyboard = user();
    approvals = [{ ...APPROVAL, argv: ["config", "set", "two words", "", "[secret]"] }];
    renderTab(userApprovalEntryId(4));
    const call = await screen.findByRole("region", { name: "Redacted call" });
    await keyboard.click(within(call).getByRole("button", { name: "Copy" }));
    expect(await navigator.clipboard.readText()).toBe(
      'overlord config set "two words" "" "[secret]"',
    );

    approvals = [
      {
        ...APPROVAL,
        argv: ["lens", "weather", "sends to", "api.example.com", "as query appid"],
        requester: "weather",
        requester_kind: "lens",
        verb: "egress secret",
      },
    ];
    await act(() => client.invalidateQueries());
    const egress = await screen.findByRole("region", { name: "Let lens weather use a secret?" });
    expect(
      within(egress).getByText("lens weather sends to api.example.com as query appid"),
    ).toBeTruthy();
    expect(within(egress).queryByRole("button", { name: "Copy" })).toBeNull();
  });

  it("approves from the reader only: Approve and Deny sit in its action bar, the redacted call above them", async () => {
    renderTab(userApprovalEntryId(4));
    const region = await screen.findByRole("region", { name: "Run merge admin ask for you?" });
    expect(within(region).getByRole("region", { name: "Redacted call" }).textContent).toContain(
      "overlord merge admin ask --repo o/r --pr 7",
    );
    expect(region.querySelector("[data-reader-primary]")?.textContent).toBe("Approve");
    await user().click(within(region).getByRole("button", { name: "Approve" }));
    await passHold();
    expect(calls.find((c) => c.method === "POST")).toMatchObject({
      body: { decision: "approve" },
      path: "/api/approvals/4",
    });
  });

  it("keeps Next and call copy, without offering a nonexistent draft after an approval settles", async () => {
    const keyboard = user();
    await navigator.clipboard.writeText("a previous clipboard entry");
    renderTab(userApprovalEntryId(4));
    const region = await screen.findByRole("region", { name: "Run merge admin ask for you?" });
    approvals = [];
    await act(() => client.invalidateQueries());
    expect((await within(region).findByRole("status")).textContent).toMatch(/Decided elsewhere/u);
    expect(within(region).queryByRole("button", { name: "Copy my draft" })).toBeNull();
    expect(await navigator.clipboard.readText()).toBe("a previous clipboard entry");
    expect(within(region).getByRole("button", { name: /^Cite %/u })).toBeTruthy();
    await keyboard.click(within(region).getByRole("button", { name: "Copy" }));
    expect(await navigator.clipboard.readText()).toBe("overlord merge admin ask --repo o/r --pr 7");
    await keyboard.click(within(region).getByRole("button", { name: "Next question ↓" }));
    expect(await screen.findByRole("region", { name: "Keep the old route?" })).toBeTruthy();
  });

  it("locks a form answered elsewhere under the status banner, keeping Next question and the owner's draft", async () => {
    renderTab(askEntryId(14));
    const region = await screen.findByRole("region", { name: "Which region for the index?" });
    await user().type(within(region).getByRole("textbox", { name: /region/iu }), "kept");
    snapshot = { ...fixture, asks: ASKS.filter((a) => a.id !== 14) };
    await act(() => client.invalidateQueries());
    const banner = await screen.findByRole("status");
    expect(banner.textContent).toMatch(/Answered elsewhere\. Nothing you entered here was sent\./u);
    await waitFor(() =>
      expect(
        (within(region).getByRole("textbox", { name: /region/iu }) as HTMLInputElement).disabled,
      ).toBe(true),
    );
    expect(
      (within(region).getByRole("textbox", { name: /region/iu }) as HTMLInputElement).value,
    ).toBe("kept");
    expect(within(region).getByRole("button", { name: "Next question ↓" })).toBeTruthy();
    expect(within(region).getByRole("button", { name: "Copy my draft" })).toBeTruthy();
  });
});
