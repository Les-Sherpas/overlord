import type { Followup, TodoListed } from "@overlord/api/client/types.gen";
import { zFollowupAnswerBody, zTodos } from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { COMMITMENT, CREATE, DECISION, followup, UPDATE } from "@overlord/api/testing/followups";
import { when } from "@overlord/core/inbox/followups";
import type { Act } from "@overlord/core/panel/actions";
import { Ctx, type PanelContext } from "@overlord/core/panel/context";
import { LOCALE } from "@overlord/core/time";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { lastNotice } from "@/test/notices";
import { FollowupList } from "./FollowupList";
import { TodoActions } from "./TodoActions";

const PROJECT = "/test/workspace";
const BASE: TodoListed = (() => {
  const [first] = zTodos.parse(fixture.todos);
  if (first === undefined) {
    throw new Error("the snapshot fixture lists no todo");
  }
  return first;
})();
let calls: Call[] = [];
const posted = (action: string) =>
  calls.filter((c) => c.method === "POST" && c.path.endsWith(`/${action}`));

/** The panel around the list: every action run as the panel runs it. */
function Panel({ children }: { readonly children: ReactNode }) {
  const ctx: PanelContext = {
    act: (a: Act) => void a.run().catch(() => undefined),
    openAsk: () => undefined,
    hrefOf: () => "#",
    open: () => undefined,
    project: PROJECT,
    prompt: () => undefined,
    vocab: {},
  };
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return (
    <QueryClientProvider client={client}>
      <Ctx value={ctx}>{children}</Ctx>
    </QueryClientProvider>
  );
}

function list(...followups: Followup[]) {
  render(
    <Panel>
      <FollowupList todo={{ ...BASE, followups }} />
    </Panel>,
  );
}

afterEach(cleanup);

describe("a decision", () => {
  beforeEach(() => {
    calls = serve({
      "POST /api/followups/:id/draft": ({ body }) => ({
        followup: {
          ...DECISION,
          answer: zFollowupAnswerBody.parse(body).answer,
          draft: "Yep, on it today.",
        },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
      "POST /api/followups/:id/send": () => ({
        followup: { ...DECISION, answer: "yes", state: "done" },
        todo_state: "done",
      }),
    });
  });

  it("drafts Yes in the user's voice, sends only what they edited, on Send", async () => {
    list(DECISION);
    await userEvent.click(screen.getByRole("button", { name: "Yes" }));
    const dialog = await screen.findByRole("dialog");
    expect(posted("draft").map((c) => c.body)).toEqual([{ answer: "yes" }]);
    const box = await within(dialog).findByRole("textbox");
    expect(within(dialog).getByText("Bob Chen on Slack")).toBeTruthy();
    expect(posted("send")).toEqual([]);
    await userEvent.clear(box);
    await userEvent.type(box, "Yes, reviewing it this afternoon.");
    await userEvent.click(within(dialog).getByRole("button", { name: /^Send/u }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(posted("send").map((c) => c.body)).toEqual([
      { answer: "yes", body: "Yes, reviewing it this afternoon." },
    ]);
    expect(lastNotice()).toMatchObject({
      kind: "success",
      title: "Sent to Bob Chen on Slack",
    });
  });

  it("cancelled, sends nothing", async () => {
    list(DECISION);
    await userEvent.click(screen.getByRole("button", { name: "No" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByRole("textbox");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(posted("draft").map((c) => c.body)).toEqual([{ answer: "no" }]);
    expect(posted("send")).toEqual([]);
  });

  it("copies an answer overlord can't send, and says why", async () => {
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...DECISION, answer: "yes", draft: "Oui, je regarde." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
      "POST /api/followups/:id/send": () => ({
        body: "Oui, je regarde.",
        followup: { ...DECISION, answer: "yes", result: { copied: true }, state: "done" },
        reason: "no Slack token",
        todo_state: "done",
      }),
    });
    list(DECISION);
    await userEvent.click(screen.getByRole("button", { name: "Yes" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByRole("textbox");
    await userEvent.click(within(dialog).getByRole("button", { name: /^Send/u }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("Oui, je regarde."));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "paste it in Slack (no Slack token)",
        kind: "success",
        title: "Copied",
      }),
    );
  });

  it("shows a refused send in the dialog and keeps the text", async () => {
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...DECISION, answer: "yes", draft: "Yes." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
      "POST /api/followups/:id/send": () =>
        Response.json({ error: "todo T1 no longer cites slack:C1/1700.1" }, { status: 409 }),
    });
    list(DECISION);
    await userEvent.click(screen.getByRole("button", { name: "Yes" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByRole("textbox");
    await userEvent.click(within(dialog).getByRole("button", { name: /^Send/u }));
    expect(await within(dialog).findByText(/no longer cites/u)).toBeTruthy();
    expect((within(dialog).getByRole("textbox") as HTMLTextAreaElement).value).toBe("Yes.");
  });
});

describe("a commitment", () => {
  it("Refuse asks why, drafts the refusal with it, and sends what the user confirmed", async () => {
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...COMMITMENT, answer: "no", draft: "Pas cette semaine, désolé." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
      "POST /api/followups/:id/send": () => ({
        followup: { ...COMMITMENT, answer: "no", state: "done" },
        todo_state: "cancelled",
      }),
    });
    list(COMMITMENT);
    expect(screen.getByText("Prepare the demo deck")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Refuse…" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(within(dialog).getByRole("textbox"), "No room this sprint");
    await userEvent.click(within(dialog).getByRole("button", { name: "Draft the refusal" }));
    await waitFor(() =>
      expect((within(dialog).getByRole("textbox") as HTMLTextAreaElement).value).toBe(
        "Pas cette semaine, désolé.",
      ),
    );
    expect(posted("draft").map((c) => c.body)).toEqual([
      { answer: "no", comment: "No room this sprint" },
    ]);
    await userEvent.click(within(dialog).getByRole("button", { name: /^Send/u }));
    await waitFor(() =>
      expect(posted("send").map((c) => c.body)).toEqual([
        { answer: "no", body: "Pas cette semaine, désolé." },
      ]),
    );
  });

  it("Accept sends its acknowledgement at once", async () => {
    calls = serve({
      "POST /api/followups/:id/accept": () => ({
        followup: { ...COMMITMENT, answer: "yes", state: "done" },
        todo_state: "in_progress",
      }),
    });
    list(COMMITMENT);
    await userEvent.click(screen.getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(posted("accept")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("says its deadline as the day it resolved to, never the message's word", () => {
    const ask = { ask: "Buy the mattress", deadline: "aujourd'hui", due: "2026-11-26", to: null };
    list(followup({ ...COMMITMENT, commitment: { ...ask, language: "fr", origin: "made" } }));
    const day = new Date(2026, 10, 26).toLocaleDateString(LOCALE, {
      day: "numeric",
      month: "short",
    });
    expect(screen.getByText(`· by ${day}`)).toBeTruthy();
    expect(screen.queryByText(/aujourd'hui/u)).toBeNull();
  });

  it("says only its deadline when its ask repeats the todo's title, which the panel already shows", () => {
    const ask = { ask: "Buy the mattress.", deadline: null, due: "2026-11-26", to: null };
    const f = followup({ ...COMMITMENT, commitment: { ...ask, language: "en", origin: "made" } });
    render(
      <Panel>
        <FollowupList todo={{ ...BASE, followups: [f], title: "buy the mattress" }} />
      </Panel>,
    );
    const day = new Date(2026, 10, 26).toLocaleDateString(LOCALE, {
      day: "numeric",
      month: "short",
    });
    expect(screen.getByText(`by ${day}`)).toBeTruthy();
    expect(screen.queryByText(/mattress/iu)).toBeNull();
  });
});

describe("a calendar change", () => {
  it("create shows the new event and its calendar, and orders it only on Confirm", async () => {
    calls = serve({
      "POST /api/followups/:id/apply": () => ({ ...CREATE, scout: "overlord", state: "sending" }),
    });
    list(CREATE);
    expect(screen.getByText(/work calendar/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Create event…" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Sync on PR #4650")).toBeTruthy();
    expect(within(dialog).getByText("bob@example.com")).toBeTruthy();
    expect(within(dialog).getByText("This event goes on your work calendar.")).toBeTruthy();
    expect(posted("apply")).toEqual([]);
    await userEvent.click(within(dialog).getByRole("checkbox"));
    await userEvent.click(within(dialog).getByRole("button", { name: "Create event" }));
    await waitFor(() => expect(posted("apply").map((c) => c.body)).toEqual([{ notify: false }]));
    expect(lastNotice()).toMatchObject({
      kind: "success",
      title: "Overlord is making the change on your work calendar",
    });
  });

  it("stalled create previews the event and sends the retry only on Confirm", async () => {
    const stalled = followup({
      ...CREATE,
      dispatched_ts: Date.now() / 1000 - 601,
      state: "sending",
    });
    calls = serve({
      "POST /api/followups/:id/apply": () => ({ ...stalled, dispatched_ts: Date.now() / 1000 }),
    });
    list(stalled);
    await userEvent.click(screen.getByRole("button", { name: "Create event again" }));
    const dialog = within(await screen.findByRole("dialog"));
    expect(dialog.getByText("Sync on PR #4650")).toBeTruthy();
    expect(posted("apply")).toEqual([]);
    await userEvent.click(dialog.getByRole("button", { name: "Create event" }));
    await waitFor(() =>
      expect(posted("apply").map((call) => call.body)).toEqual([{ notify: true }]),
    );
  });

  it.each(["panel", "row"] as const)(
    "an earlier confirmation does not close the next opening of the same %s dialog",
    async (surface) => {
      let complete = () => {};
      const gate = new Promise<void>((resolve) => {
        complete = resolve;
      });
      calls = serve({
        "POST /api/followups/:id/apply": async () => {
          await gate;
          return { ...CREATE, scout: "overlord", state: "sending" };
        },
      });
      const todo = { ...BASE, followups: [CREATE] };
      render(
        <Panel>
          {surface === "panel" ? (
            <FollowupList todo={todo} />
          ) : (
            <TodoActions todo={todo} variant="row" />
          )}
        </Panel>,
      );
      const open = async () => {
        if (surface === "row") {
          await userEvent.click(screen.getByRole("button", { name: /^Actions for/u }));
        }
        await userEvent.click(
          await screen.findByRole(surface === "panel" ? "button" : "menuitem", {
            name: "Create event…",
          }),
        );
        return within(await screen.findByRole("dialog"));
      };
      try {
        const first = await open();
        await userEvent.click(first.getByRole("button", { name: "Create event" }));
        await waitFor(() => expect(posted("apply")).toHaveLength(1));
        await userEvent.click(first.getByRole("button", { name: "Cancel" }));

        const second = await open();
        await userEvent.click(second.getByRole("checkbox"));
        complete();
        await waitFor(() =>
          expect(lastNotice()).toMatchObject({
            kind: "success",
            title: "Overlord is making the change on your work calendar",
          }),
        );
        expect(
          within(screen.getByRole("dialog")).getByRole("checkbox", { checked: false }),
        ).toBeTruthy();
      } finally {
        complete();
      }
    },
  );

  it("update has a scout find the event as it opens", async () => {
    calls = serve({
      "POST /api/followups/:id/lookup": () => ({ ...UPDATE, scout: "overlord", state: "looking" }),
    });
    list(UPDATE);
    await userEvent.click(screen.getByRole("button", { name: "Update event…" }));
    await waitFor(() => expect(posted("lookup")).toHaveLength(1));
    expect(screen.queryByRole("button", { name: "Update event" })).toBeNull();
  });

  it("update, once found, shows each field before and after, and Confirm orders it", async () => {
    const ready = followup({
      ...UPDATE,
      current: {
        end: "2026-12-03T11:00:00+01:00",
        start: "2026-12-03T10:00:00+01:00",
        title: "Dentist",
      },
      event_id: "ev1",
      state: "ready",
    });
    calls = serve({
      "POST /api/followups/:id/apply": () => ({ ...ready, scout: "overlord", state: "sending" }),
    });
    list(ready);
    await userEvent.click(screen.getByRole("button", { name: "Update event…" }));
    const dialog = await screen.findByRole("dialog");
    const was = when({ end: "2026-12-03T11:00:00+01:00", start: "2026-12-03T10:00:00+01:00" });
    const will = when({ end: "2026-12-04T11:00:00+01:00", start: "2026-12-04T10:00:00+01:00" });
    expect(within(dialog).getByText(was ?? "")).toBeTruthy();
    expect(within(dialog).getByText(will ?? "")).toBeTruthy();
    expect(posted("lookup")).toEqual([]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Update event" }));
    await waitFor(() => expect(posted("apply").map((c) => c.body)).toEqual([{ notify: false }]));
  });

  it("says plainly why an event was not found, and offers to look again", async () => {
    calls = serve({});
    const failed = followup({
      ...UPDATE,
      error: "no event on your personal calendar matches “Dentist” on Dec 3",
      state: "failed",
    });
    list(failed);
    expect(screen.getByText(/no event on your personal calendar/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Update event again" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Look again" })).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: "Update event" })).toBeNull();
  });

  it("a done change links its event", () => {
    calls = serve({});
    list(followup({ ...CREATE, result: { link: "https://cal.example/e1" }, state: "done" }));
    expect(screen.getByText("Event created on your work calendar")).toBeTruthy();
    expect(screen.getByRole("link", { name: /Open/u }).getAttribute("href")).toBe(
      "https://cal.example/e1",
    );
    expect(screen.queryByRole("button", { name: /event/u })).toBeNull();
  });
});

describe("the row menu", () => {
  it("offers the follow-ups first, each opening its dialog", async () => {
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...DECISION, answer: "no", draft: "Pas cette semaine." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
    });
    render(
      <Panel>
        <TodoActions todo={{ ...BASE, followups: [DECISION, CREATE] }} variant="row" />
      </Panel>,
    );
    await userEvent.click(screen.getByRole("button", { name: /^Actions for/u }));
    const items = await screen.findAllByRole("menuitem");
    expect(items.slice(0, 3).map((i) => i.textContent)).toEqual([
      "Yes: Review Bob's PR #4650?",
      "No: Review Bob's PR #4650?",
      "Create event…",
    ]);
    await userEvent.click(screen.getByRole("menuitem", { name: /^No:/u }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading", { name: "Answer No" })).toBeTruthy();
    await waitFor(() => expect(posted("draft").map((c) => c.body)).toEqual([{ answer: "no" }]));
  });

  /** The row menu of a todo with these follow-ups, open. */
  async function openMenu(todo: Partial<TodoListed>) {
    render(
      <Panel>
        <TodoActions todo={{ ...BASE, ...todo }} variant="row" />
      </Panel>,
    );
    await userEvent.click(screen.getByRole("button", { name: /^Actions for/u }));
    await screen.findAllByRole("menuitem");
  }

  it("opens Yes on a decision's Yes", async () => {
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...DECISION, answer: "yes", draft: "Oui." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
    });
    await openMenu({ followups: [DECISION] });
    await userEvent.click(screen.getByRole("menuitem", { name: /^Yes:/u }));
    expect(
      within(await screen.findByRole("dialog")).getByRole("heading", { name: "Answer Yes" }),
    ).toBeTruthy();
    await waitFor(() => expect(posted("draft").map((c) => c.body)).toEqual([{ answer: "yes" }]));
  });

  it("accepts a commitment at once from its Accept, and refuses it through a dialog", async () => {
    calls = serve({
      "POST /api/followups/:id/accept": () => ({
        followup: { ...COMMITMENT, answer: "yes", state: "done" },
        todo_state: "in_progress",
      }),
    });
    await openMenu({ followups: [COMMITMENT] });
    expect(screen.getByRole("menuitem", { name: "Accept: Prepare the demo deck" })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: /^Accept:/u }));
    await waitFor(() => expect(posted("accept")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
    cleanup();
    await openMenu({ followups: [COMMITMENT] });
    await userEvent.click(screen.getByRole("menuitem", { name: "Refuse: Prepare the demo deck" }));
    expect(
      within(await screen.findByRole("dialog")).getByRole("heading", { name: "Refuse" }),
    ).toBeTruthy();
  });

  it("offers to tell a commitment's person it is done once the todo is, and opens that message", async () => {
    calls = serve({
      "POST /api/followups/:id/draft": () => ({
        followup: { ...COMMITMENT, answer: "done", draft: "C'est fait." },
        target: { channel: "slack", msg_id: "C1/1700.1", recipient: "Bob Chen" },
      }),
    });
    await openMenu({
      commitment: "asked",
      followups: [{ ...COMMITMENT, answer: "yes", state: "done" }],
      state: "done",
    });
    await userEvent.click(screen.getByRole("menuitem", { name: "Tell them it's done…" }));
    expect(
      within(await screen.findByRole("dialog")).getByRole("heading", {
        name: "Tell them it's done",
      }),
    ).toBeTruthy();
  });

  it("shows a sending done reply in the panel without offering to resend it in either surface", async () => {
    calls = serve({});
    const committed = {
      commitment: "asked",
      followups: [
        { ...COMMITMENT, answer: "yes", state: "done" },
        followup({ draft: "C'est fait.", id: 8, kind: "done", state: "sending" }),
      ],
      state: "done",
    } satisfies Partial<TodoListed>;
    render(
      <Panel>
        <FollowupList todo={{ ...BASE, ...committed }} />
      </Panel>,
    );
    expect(screen.getByRole("status").textContent).toBe("Sending…");
    expect(screen.queryByRole("button", { name: "Tell them it's done…" })).toBeNull();
    cleanup();

    await openMenu(committed);
    expect(screen.queryByRole("menuitem", { name: "Tell them it's done…" })).toBeNull();
  });

  it("offers nothing to follow up once every follow-up is done", async () => {
    calls = serve({});
    render(
      <Panel>
        <TodoActions
          todo={{ ...BASE, followups: [{ ...DECISION, state: "done" }] }}
          variant="row"
        />
      </Panel>,
    );
    await userEvent.click(screen.getByRole("button", { name: /^Actions for/u }));
    await screen.findAllByRole("menuitem");
    expect(screen.queryByText("Follow up")).toBeNull();
  });
});

describe("the set-aside hint", () => {
  const HINT = /sets a follow-up aside/u;

  it("is said once under the heading for however many follow-ups offer the ✕", () => {
    calls = serve({});
    list(DECISION, COMMITMENT);
    expect(screen.getAllByText(HINT)).toHaveLength(1);
  });

  it("is left out once every follow-up is done", () => {
    calls = serve({});
    list({ ...DECISION, state: "done" });
    expect(screen.queryByText(HINT)).toBeNull();
  });
});

describe("a done follow-up's panel line", () => {
  it("draws the line under a done answer in the panel", () => {
    calls = serve({});
    list(followup({ ...DECISION, answer: "no", state: "done" }));
    expect(screen.getByText("Answered No, sent to Bob Chen on Slack")).toBeTruthy();
  });
});
