import type { Snapshot, TodoListed } from "@overlord/api/client/types.gen";
import { zBulkBody, zTodoLevelBody, zTodoStateBody, zTodos } from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { todosPage } from "@overlord/api/testing/todos";
import { inboxQuery } from "@overlord/api/todos";
import { INBOX_VIEW } from "@overlord/core/inbox/view";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { lastOfKind } from "@/test/notices";
import { InboxPage } from "./InboxPage";

const PROJECT = "/test/workspace";
const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);
const TITLE = "Answer billing thread";
const OTHER = "Renew the domain";

/** overlordd's todos: what a write changes and the next `GET /api/todos` reads. */
let held: TodoListed[] = [];
let calls: Call[] = [];
/** Holds overlordd's answer to the next level write until called; null answers at once. */
let gate: Promise<void> | null = null;
/** overlordd refuses the next write with this, once. */
let refusal: string | null = null;

/** The states that close a todo: its band goes with them, as overlordd's does. */
const CLOSING: ReadonlySet<string> = new Set(["done", "cancelled", "stale", "noise"]);

const ran = (action: string): Call[] => calls.filter((c) => c.path.endsWith(`/${action}`));

/** overlordd's answer to a write on `id`: `change` applied to it, or the refusal waiting. */
async function write(id: string | undefined, change: Partial<TodoListed>): Promise<unknown> {
  await gate;
  if (refusal !== null) {
    const error = refusal;
    refusal = null;
    return Response.json({ error }, { status: 409 });
  }
  held = held.map((t) => (t.id === id ? { ...t, ...change } : t));
  return held.find((t) => t.id === id);
}

beforeEach(() => {
  cleanup();
  held = zTodos.parse(fixture.todos);
  gate = null;
  refusal = null;
  calls = serve({
    "GET /api/todos": ({ query }) => todosPage(held, query),
    "POST /api/todos/:id/level": ({ params, body }) =>
      write(params.id, { level: zTodoLevelBody.parse(body).level }),
    "POST /api/todos/:id/state": ({ params, body }) => {
      const { state } = zTodoStateBody.parse(body);
      return write(params.id, { band: CLOSING.has(state) ? "closed" : "needs", state });
    },
    "POST /api/todos/:id/undo": ({ params }) => write(params.id, { level: "NONE", state: "new" }),
    "POST /api/todos/bulk": async ({ body }) => {
      const { ids, level, state } = zBulkBody.parse(body);
      const change: Partial<TodoListed> = {
        ...(level === undefined ? {} : { level }),
        ...(state === undefined ? {} : { band: CLOSING.has(state) ? "closed" : "needs", state }),
      };
      const results = [];
      for (const id of ids) {
        results.push({ id, ok: true, todo: await write(id, change) });
      }
      return { results };
    },
  });
});

/** The Inbox as its route draws it: the rows from overlordd's answer, refetched after every action. */
function Harness() {
  const answer = useQuery(inboxQuery(PROJECT, INBOX_VIEW, 1, 50));
  const [shown, show] = useState<string | null>(null);
  return (
    <InboxPage
      hrefOf={() => "#"}
      now={NOW}
      onView={vi.fn()}
      open={vi.fn()}
      panel={{ hrefOf: (id) => `/messages?todo=${id}`, show, shown }}
      project={PROJECT}
      snapshot={SNAPSHOT}
      todos={{
        counts: answer.data?.counts,
        error: null,
        paging: { loading: false, onPage: vi.fn(), onSize: vi.fn(), page: 1, size: 50 },
        rows: answer.data?.items ?? [],
        total: answer.data?.total ?? 0,
      }}
      view={INBOX_VIEW}
    />
  );
}

async function renderInbox(): Promise<void> {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <SidebarProvider>
        <Harness />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  await screen.findByText(TITLE);
}

const table = () => screen.getByRole("table", { name: "Messages" });
const priority = (title = TITLE) =>
  within(table()).getByRole("button", { name: new RegExp(`^Priority of ${title}: `, "u") });
const state = (title = TITLE) =>
  within(table()).getByRole("button", { name: new RegExp(`^State of ${title}: `, "u") });

/** Runs the Undo the last receipt offers. */
function undoFromNotice(): void {
  lastOfKind("success")?.undo?.run();
}

describe("the Priority cell", () => {
  it("lists every level with the current one checked, and opens no panel", async () => {
    await renderInbox();
    expect(priority().getAttribute("aria-label")).toBe(`Priority of ${TITLE}: none`);
    await userEvent.click(priority());
    const menu = await screen.findByRole("menu");
    expect(
      within(menu)
        .getAllByRole("menuitemradio")
        .map((o) => o.textContent),
    ).toEqual(["critical", "high", "medium", "low", "none"]);
    expect(
      within(menu).getByRole("menuitemradio", { name: "none" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.queryByRole("region", { name: TITLE })).toBeNull();
  });

  it("draws the pick before overlordd answers, saves it, and Undo puts the level back", async () => {
    // The client's lib predates `Promise.withResolvers`.
    let answer = () => {};
    gate = new Promise((resolve) => {
      answer = resolve;
    });
    await renderInbox();
    await userEvent.click(priority());
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "high" }));
    await waitFor(() =>
      expect(priority().getAttribute("aria-label")).toBe(`Priority of ${TITLE}: high`),
    );
    expect(screen.queryByRole("menu")).toBeNull();
    answer();
    await waitFor(() =>
      expect(ran("level").map((c) => [c.path, c.body])).toEqual([
        ["/api/todos/F/level", { level: "HIGH" }],
      ]),
    );
    await waitFor(() =>
      expect(lastOfKind("success")).toMatchObject({ body: TITLE, title: "Priority high" }),
    );
    undoFromNotice();
    await waitFor(() => expect(ran("undo").map((c) => c.path)).toEqual(["/api/todos/F/undo"]));
    await waitFor(() =>
      expect(priority().getAttribute("aria-label")).toBe(`Priority of ${TITLE}: none`),
    );
  });

  it("puts the level back and says why when overlordd refuses it", async () => {
    refusal = "locked";
    await renderInbox();
    await userEvent.click(priority());
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "low" }));
    await waitFor(() =>
      expect(lastOfKind("error")).toMatchObject({ body: expect.stringContaining("locked") }),
    );
    expect(priority().getAttribute("aria-label")).toBe(`Priority of ${TITLE}: none`);
  });

  it("works from the keyboard: Enter opens, arrows move, Enter picks", async () => {
    await renderInbox();
    const user = userEvent.setup();
    priority().focus();
    await user.keyboard("{Enter}");
    await screen.findByRole("menu");
    await waitFor(() => expect(document.activeElement?.textContent).toBe("critical"));
    await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
    await waitFor(() => expect(ran("level").map((c) => c.body)).toEqual([{ level: "MEDIUM" }]));
  });

  it("closes on Escape with nothing saved and gives focus back", async () => {
    await renderInbox();
    const user = userEvent.setup();
    priority().focus();
    await user.keyboard(" ");
    await screen.findByRole("menu");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(document.activeElement).toBe(priority());
    expect(ran("level")).toEqual([]);
  });
});

describe("the State cell", () => {
  it("names a new todo Not started, and offers the states the user can set", async () => {
    await renderInbox();
    expect(state().textContent).toContain("not started");
    await userEvent.click(state());
    const menu = await screen.findByRole("menu");
    expect(
      within(menu)
        .getAllByRole("menuitemradio")
        .map((o) => o.textContent),
    ).toEqual(["not started", "in progress", "done", "cancelled", "stale", "noise"]);
    expect(screen.queryByRole("region", { name: TITLE })).toBeNull();
  });

  it("moves a todo in progress, the row staying, with Undo", async () => {
    await renderInbox();
    await userEvent.click(state());
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "in progress" }));
    await waitFor(() => expect(state().textContent).toContain("in progress"));
    await waitFor(() =>
      expect(ran("state").map((c) => c.body)).toEqual([{ state: "in_progress" }]),
    );
    await waitFor(() => expect(lastOfKind("success")?.undo).toBeDefined());
  });

  it("closes a todo as its ⋯ menu does: the row leaves at once", async () => {
    await renderInbox();
    await userEvent.click(state());
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "done" }));
    await waitFor(() => expect(within(table()).queryByText(TITLE)).toBeNull());
    expect(ran("state").map((c) => c.body)).toEqual([{ state: "done" }]);
  });

  it("shows a state set elsewhere checked and disabled, saying what set it", async () => {
    held = held.map((t) => (t.id === "F" ? { ...t, note: "which day?", state: "ask" } : t));
    await renderInbox();
    await userEvent.click(state());
    const current = await screen.findByRole("menuitemradio", { name: /^ask/u });
    expect(current.getAttribute("aria-checked")).toBe("true");
    expect(current.getAttribute("aria-disabled")).toBe("true");
    expect(current.textContent).toContain("waiting on your answer");
  });
});

describe("the selection bar", () => {
  it("sets the priority of every chosen todo not already at it, under one notice", async () => {
    held = held.map((t) => (t.title === OTHER ? { ...t, level: "HIGH" } : t));
    await renderInbox();
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "Priority" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "high" }));
    await waitFor(() => expect(lastOfKind("success")).toBeDefined());
    expect(ran("bulk").map((c) => c.body)).toEqual([
      { action: "level", ids: ["F"], level: "HIGH" },
    ]);
    expect(lastOfKind("success")).toMatchObject({
      body: "1 already so",
      title: "1 todo set to priority high",
    });
  });

  it("moves every chosen todo to a state picked from State", async () => {
    await renderInbox();
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "State" }));
    await userEvent.click(await screen.findByRole("menuitemradio", { name: "in progress" }));
    await waitFor(() => expect(ran("bulk")).toHaveLength(1));
    expect(ran("bulk").map((c) => c.body)).toEqual([
      { action: "state", ids: ["E", "F"], state: "in_progress" },
    ]);
  });

  it("leads a phone's selection bar with Done and Postpone, labelled, and keeps the rest and State in More", async () => {
    stubMatchMedia(true);
    try {
      await renderInbox();
      const [first] = within(table()).getAllByRole("checkbox");
      if (first === undefined) {
        throw new Error("a row to select");
      }
      await userEvent.click(first);
      const bar = screen.getByRole("toolbar", { name: "Selection" });
      expect(within(bar).getByRole("button", { name: "Done" })).toBeTruthy();
      expect(within(bar).getByRole("button", { name: "Postpone" })).toBeTruthy();
      expect(within(bar).queryByRole("button", { name: "Stale" })).toBeNull();
      await userEvent.click(within(bar).getByRole("button", { name: "More" }));
      const more = await screen.findByRole("menu");
      for (const name of ["Hand off", "Cancelled", "Stale", "Noise"]) {
        expect(within(more).getByRole("menuitem", { name })).toBeTruthy();
      }
      await userEvent.click(within(more).getByRole("menuitem", { name: "State" }));
      await userEvent.click(await screen.findByRole("menuitemradio", { name: "in progress" }));
      await waitFor(() => expect(ran("bulk")).toHaveLength(1));
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
