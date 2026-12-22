import type { Snapshot, TodoCounts, TodoListed } from "@overlord/api/client/types.gen";
import { zBulkBody, zSeenBody, zTodos } from "@overlord/api/client/zod.gen";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import many from "@overlord/api/testing/fixtures/todos-150.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { todosCounts, todosPage } from "@overlord/api/testing/todos";
import { inboxQuery } from "@overlord/api/todos";
import { bulkAct } from "@overlord/core/inbox/bulk";
import type { Paging } from "@overlord/core/inbox/useInboxPage";
import { INBOX_VIEW } from "@overlord/core/inbox/view";
import { LOCALE } from "@overlord/core/time";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import slackLogo from "@/assets/source-icons/slack.svg";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { lastNotice, lastOfKind } from "@/test/notices";
import { InboxPage } from "./InboxPage";

const PROJECT = "/test/workspace";
/** The default view's bands: every todo the user can act on. */
const OPEN = "needs,hand,later";
/** The fixture's clock, epoch ms. */
const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);
const FEW: TodoListed[] = zTodos.parse(fixture.todos);
const MANY: TodoListed[] = zTodos.parse(many);

let calls: Call[] = [];
/** The refusal overlordd answers the next postpone, or the first id of the next bulk call, with, once. */
let refusal: string | null = null;

/** The todo overlordd gives back once it acted on `id`. */
function todo(id: string | undefined): TodoListed {
  const found = [...FEW, ...MANY].find((t) => t.id === id);
  if (found === undefined) {
    throw new Error(`no todo ${id}`);
  }
  return found;
}

/** The requests that ran `action` (`postpone`, `state`, `undo`, `seen`), in order. */
const ran = (action: string): Call[] => calls.filter((c) => c.path.endsWith(`/${action}`));

/** The bulk requests, in order: each one call for a whole selection. */
const bulked = (): Call[] => calls.filter((c) => c.path === "/api/todos/bulk");

/** overlordd's answer to a bulk call: each id acted on, its todo given back; the first refused while `refusal` is set. */
const bulk: Handler = ({ body }) => {
  const { ids } = zBulkBody.parse(body);
  const error = refusal;
  refusal = null;
  return {
    results: ids.map((id, i) =>
      i === 0 && error !== null
        ? { error, id, ok: false, status: 409 }
        : { id, ok: true, todo: todo(id) },
    ),
  };
};

beforeEach(() => {
  refusal = null;
  calls = serve({
    "POST /api/todos/:id/postpone": ({ params }) => {
      if (refusal === null) {
        return todo(params.id);
      }
      const error = refusal;
      refusal = null;
      return Response.json({ error }, { status: 409 });
    },
    "POST /api/todos/:id/state": ({ params }) => todo(params.id),
    "POST /api/todos/:id/undo": ({ params }) => todo(params.id),
    "POST /api/todos/bulk": bulk,
    "POST /api/todos/seen": ({ body }) => ({ seen: zSeenBody.parse(body).ids.length }),
    "POST /api/todos/send": () => todo("F"),
  });
});

/** One page as overlordd answers it (the rows, the count the view matches, the menu counts), and where it sits. */
type PageProps = {
  readonly counts?: TodoCounts;
  /** The todos read's failure, drawn in place of the table. */
  readonly error?: string;
  readonly total?: number;
  readonly paging?: Partial<Paging>;
};

function Harness({
  rows,
  snapshot,
  counts,
  error,
  total,
  paging,
  onView,
}: {
  readonly rows: readonly TodoListed[];
  readonly snapshot: Snapshot;
  readonly counts?: TodoCounts | undefined;
  readonly error: string | null;
  readonly total: number;
  readonly paging: Paging;
  readonly onView: (view: typeof INBOX_VIEW) => void;
}) {
  const [view, setView] = useState(INBOX_VIEW);
  const [shown, show] = useState<string | null>(null);
  return (
    <InboxPage
      hrefOf={(link) => (link.to === "/sessions/$name" ? `/sessions/${link.params.name}` : "#")}
      now={NOW}
      onView={(next) => {
        setView(next);
        onView(next);
      }}
      open={vi.fn()}
      panel={{ hrefOf: (id) => `/messages?todo=${id}`, show, shown }}
      project={PROJECT}
      snapshot={snapshot}
      todos={{ counts, error, paging, rows, total }}
      view={view}
    />
  );
}

function renderInbox(
  rows: readonly TodoListed[] = FEW,
  snapshot: Snapshot = SNAPSHOT,
  page: PageProps = {},
  onView: (view: typeof INBOX_VIEW) => void = vi.fn(),
): Paging {
  window.localStorage.clear();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const paging: Paging = {
    loading: false,
    onPage: vi.fn(),
    onSize: vi.fn(),
    page: 1,
    size: 50,
    ...page.paging,
  };
  render(
    <QueryClientProvider client={client}>
      <SidebarProvider>
        <Harness
          counts={page.error === undefined ? (page.counts ?? todosCounts(rows)) : undefined}
          error={page.error ?? null}
          onView={onView}
          paging={paging}
          rows={rows}
          snapshot={snapshot}
          total={page.total ?? rows.length}
        />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return paging;
}

function table(): HTMLElement {
  return screen.getByRole("table", { name: "Messages" });
}

/** The row checkboxes on screen, each named after its todo; not the header's Select all. */
function rowBoxes(): HTMLElement[] {
  return within(table()).getAllByRole("checkbox", { name: /^Select (?!all$)/u });
}

describe("the Inbox", () => {
  it("draws the page it was handed and says which rows of how many it holds", () => {
    const page = todosPage(MANY, { band: OPEN });
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    expect(page.total).toBeGreaterThan(50);
    const pager = screen.getByRole("navigation", { name: "Pages" });
    expect(pager.textContent).toContain(`1–50 of ${page.total} todos`);
    expect(rowBoxes()).toHaveLength(page.items.length);
    // No Load more: every page is a number away.
    expect(screen.queryByRole("button", { name: /Load more/u })).toBeNull();
  });

  it("jumps to any page by its number, and steps with Next, Previous, First and Last", async () => {
    const page = todosPage(MANY, { band: OPEN });
    // Ten a page, so the list runs past the pager's neighbours.
    const pages = Math.ceil(page.total / 10);
    expect(pages).toBeGreaterThan(4);
    const paging = renderInbox(page.items, SNAPSHOT, {
      counts: page.counts,
      paging: { page: 2, size: 10 },
      total: page.total,
    });
    const pager = screen.getByRole("navigation", { name: "Pages" });
    expect(within(pager).getByRole("button", { name: "Page 2" }).getAttribute("aria-current")).toBe(
      "page",
    );
    expect(pager.textContent).toContain(`11–20 of ${page.total}`);
    await userEvent.click(within(pager).getByRole("button", { name: `Page ${pages}` }));
    await userEvent.click(within(pager).getByRole("button", { name: "Next page" }));
    await userEvent.click(within(pager).getByRole("button", { name: "Previous page" }));
    await userEvent.click(within(pager).getByRole("button", { name: "First page" }));
    await userEvent.click(within(pager).getByRole("button", { name: "Last page" }));
    expect(vi.mocked(paging.onPage).mock.calls.map(([to]) => to)).toEqual([pages, 3, 1, 1, pages]);
  });

  it("stops at the first and the last page", () => {
    const page = todosPage(MANY, { band: OPEN });
    const pages = Math.ceil(page.total / 50);
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    const pager = screen.getByRole("navigation", { name: "Pages" });
    const disabled = (name: string) =>
      within(pager).getByRole("button", { name }).hasAttribute("disabled");
    expect(disabled("First page")).toBe(true);
    expect(disabled("Previous page")).toBe(true);
    expect(disabled("Next page")).toBe(false);
    cleanup();
    renderInbox(page.items, SNAPSHOT, {
      counts: page.counts,
      paging: { page: pages },
      total: page.total,
    });
    const last = screen.getByRole("navigation", { name: "Pages" });
    expect(within(last).getByRole("button", { name: "Next page" }).hasAttribute("disabled")).toBe(
      true,
    );
    expect(within(last).getByRole("button", { name: "Last page" }).hasAttribute("disabled")).toBe(
      true,
    );
  });

  it("steps pages with ] and [, and the arrows, but not while typing in the search", async () => {
    const page = todosPage(MANY, { band: OPEN });
    const paging = renderInbox(page.items, SNAPSHOT, {
      counts: page.counts,
      paging: { page: 2, size: 10 },
      total: page.total,
    });
    await userEvent.keyboard("]");
    // user-event reads `[` as a key descriptor's opening: `[[` is the key itself.
    await userEvent.keyboard("[[");
    await userEvent.keyboard("{ArrowRight}");
    await userEvent.click(screen.getByRole("textbox", { name: "Search" }));
    await userEvent.keyboard("]");
    expect(vi.mocked(paging.onPage).mock.calls.map(([to]) => to)).toEqual([3, 1, 3]);
  });

  it("sends a page past the last one to the last", async () => {
    const page = todosPage(MANY, { band: OPEN });
    const pages = Math.ceil(page.total / 50);
    const paging = renderInbox([], SNAPSHOT, {
      counts: page.counts,
      paging: { page: pages + 4 },
      total: page.total,
    });
    await waitFor(() => expect(paging.onPage).toHaveBeenCalledWith(pages));
  });

  it("asks overlordd for page N's rows only: the offset of the pages before it, at the page size", async () => {
    calls = serve({ "GET /api/todos": ({ query }) => todosPage(MANY, query) });
    const client = new QueryClient();
    const answer = await client.fetchQuery(inboxQuery(PROJECT, INBOX_VIEW, 5, 25));
    expect(calls.at(-1)?.query).toMatchObject({ band: OPEN, limit: "25", offset: "100" });
    expect(answer.items.map((t) => t.id)).toEqual(
      todosPage(MANY, { band: OPEN, limit: "25", offset: "100" }).items.map((t) => t.id),
    );
  });

  it("changes the page size from the pager", async () => {
    const page = todosPage(MANY, { band: OPEN });
    const paging = renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    await userEvent.click(screen.getByRole("combobox", { name: "Rows per page" }));
    await userEvent.click(await screen.findByRole("option", { name: "100 per page" }));
    expect(paging.onSize).toHaveBeenCalledWith(100);
  });

  it("puts Attention and Priority on the bar and the rest behind More filters, each value counted by the server", async () => {
    const counts = todosCounts(MANY, { band: OPEN });
    renderInbox(todosPage(MANY, { band: OPEN }).items, SNAPSHOT, { counts });
    const bar = screen.getByRole("group", { name: "Filters" });
    for (const name of ["Attention", "Priority"]) {
      expect(within(bar).getByRole("button", { name: new RegExp(`^${name}: `, "u") })).toBeTruthy();
    }
    for (const name of ["State", "Age", "Source"]) {
      expect(within(bar).queryByRole("button", { name: new RegExp(`^${name}: `, "u") })).toBeNull();
    }
    // No + Filter menu: the bar is the filters.
    expect(screen.queryByRole("button", { name: "Filter" })).toBeNull();
    expect(within(bar).getByRole("button", { name: "Attention: Needs you +2" })).toBeTruthy();
    await userEvent.click(within(bar).getByRole("button", { name: "More filters" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^Age/u }));
    const today = await screen.findByRole("menuitemcheckbox", { name: /^Today/u });
    expect(today.textContent).toContain(String(counts.age.today));
    expect(screen.getByRole("menuitemcheckbox", { name: /^Older than 30 days/u })).toBeTruthy();
  });

  it("hides a state no todo holds from the State menu", async () => {
    renderInbox(FEW, SNAPSHOT, { counts: { ...todosCounts(FEW), state: { new: 2 } } });
    await userEvent.click(screen.getByRole("button", { name: "More filters" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^State/u }));
    const shown = await screen.findAllByRole("menuitemcheckbox");
    expect(shown.map((i) => i.textContent?.replace(/\d+$/u, ""))).toEqual(["not started"]);
  });

  it("lists every source the server counts, a scout with none included, in Settings' order", async () => {
    const counts = {
      ...todosCounts(FEW),
      source: { imessage: 0, slack: 1, scout: 1, whatsapp: 0 },
    };
    renderInbox(FEW, SNAPSHOT, { counts });
    await userEvent.click(screen.getByRole("button", { name: "More filters" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /^Source/u }));
    const items = await screen.findAllByRole("menuitemcheckbox");
    expect(items.map((i) => i.textContent?.replace(/\d+$/u, ""))).toEqual([
      "Slack",
      "WhatsApp",
      "iMessage",
      "scout",
    ]);
    expect(items[1]?.textContent).toContain("0");
  });

  it("ANDs a filter with the others, which the server reads, and offers Reset once off the default", async () => {
    const onView = vi.fn();
    renderInbox(FEW, SNAPSHOT, {}, onView);
    expect(screen.queryByRole("button", { name: "Reset to default" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: /^Priority: /u }));
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: /^Critical/u }));
    expect(onView).toHaveBeenLastCalledWith(
      expect.objectContaining({
        filters: { band: ["needs", "hand", "later"], level: ["CRITICAL"] },
      }),
    );
    await userEvent.keyboard("{Escape}");
    await userEvent.click(screen.getByRole("button", { name: "Reset to default" }));
    expect(onView).toHaveBeenLastCalledWith(
      expect.objectContaining({ filters: { band: ["needs", "hand", "later"] } }),
    );
  });

  it("switches Needs reply on to the old Messages page's request and groups the answered ones under the waiting ones", async () => {
    const onView = vi.fn();
    const [first, second] = FEW;
    if (first === undefined || second === undefined) throw new Error("fixture needs two todos");
    const waiting = { ...first, band: "needs", id: "w", source: "slack", state: "new" } as const;
    const answered = {
      ...second,
      band: "needs",
      id: "a",
      source: "gmail-work",
      state: "done",
    } as const;
    renderInbox([answered, waiting], SNAPSHOT, {}, onView);
    const chip = screen.getByRole("button", { name: /Needs reply/u });
    expect(chip.getAttribute("aria-pressed")).toBe("false");
    await userEvent.click(chip);
    expect(onView).toHaveBeenLastCalledWith(
      expect.objectContaining({
        filters: {
          band: ["needs", "hand", "later"],
          source: ["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"],
        },
        group: "reply",
        sort: [{ desc: true, id: "age" }],
      }),
    );
    expect(screen.getByRole("button", { name: /Needs reply/u }).getAttribute("aria-pressed")).toBe(
      "true",
    );
    const groups = screen.getAllByRole("button", { name: /To answer|Answered/u });
    expect(groups.map((g) => g.textContent?.match(/To answer|Answered/u)?.[0])).toEqual([
      "To answer",
      "Answered",
    ]);
    await userEvent.click(screen.getByRole("button", { name: /Needs reply/u }));
    expect(onView).toHaveBeenLastCalledWith(
      expect.objectContaining({ filters: { band: ["needs", "hand", "later"] }, group: null }),
    );
  });

  it("drops a filter's key once its last value is unchecked, so clearing it widens the view", async () => {
    const onView = vi.fn();
    renderInbox(FEW, SNAPSHOT, {}, onView);
    await userEvent.click(screen.getByRole("button", { name: /^Priority: /u }));
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: /^Critical/u }));
    await userEvent.keyboard("{Escape}");
    await userEvent.click(screen.getByRole("button", { name: /^Priority: /u }));
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: /^Critical/u }));
    expect(onView).toHaveBeenLastCalledWith(
      expect.objectContaining({ filters: { band: ["needs", "hand", "later"] } }),
    );
  });

  it("says how many closed todos the default view hides beside what it shows", () => {
    const page = todosPage(MANY, { band: OPEN });
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    expect(page.counts.band.closed).toBeGreaterThan(0);
    expect(
      screen.getByText(`${page.total} todos · ${page.counts.band.closed} closed hidden`),
    ).toBeTruthy();
  });

  it("asks overlordd for the age steps chosen", async () => {
    calls = serve({ "GET /api/todos": ({ query }) => todosPage(MANY, query) });
    const client = new QueryClient();
    await client.fetchQuery(
      inboxQuery(
        PROJECT,
        { ...INBOX_VIEW, filters: { ...INBOX_VIEW.filters, age: ["today", "week"] } },
        1,
        50,
      ),
    );
    expect(calls.at(-1)?.query).toMatchObject({ age: "today,week", band: OPEN });
  });

  it("marks each row with its own source, named, so two channels never look alike", () => {
    const page = todosPage(MANY, { band: OPEN });
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    const work = table().querySelector<HTMLElement>('[data-source="gmail-work"]');
    const slack = table().querySelector<HTMLElement>('[data-source="slack"]');
    expect(work?.getAttribute("aria-label")).toBe("Gmail (work)");
    expect(slack?.getAttribute("aria-label")).toBe("Slack");
    expect(work?.innerHTML).not.toBe(slack?.innerHTML);
  });

  it("reads a scan finding's source from its channel, not its citation text", () => {
    const [one] = FEW;
    if (one === undefined) {
      throw new Error("the fixture has a todo");
    }
    const accepted = {
      ...one,
      channel: "gmail-perso",
      source: "gmail-perso:1a18bee9f2d03cb5 (https://mail.google.com/x)",
      sources: [],
    };
    renderInbox([accepted]);
    expect(
      table().querySelector<HTMLElement>('[data-source="gmail-perso"]')?.getAttribute("aria-label"),
    ).toBe("Gmail (personal)");
  });

  it("draws each todo on two lines, its sender and text under the title, a blank second line when it has neither", () => {
    const [one] = MANY;
    if (one === undefined) {
      throw new Error("the fixture has a todo");
    }
    const said = {
      ...one,
      id: "said",
      sources: one.sources.map((s) => ({ ...s, sender: "Hélène" })),
      text: "Hélène: can you confirm the room?",
      title: "Confirm the room",
    };
    const silent = { ...one, id: "silent", sources: [], text: "", title: "Renew the domain" };
    renderInbox([said, silent]);
    const lines = (name: string) => {
      const link = within(table()).getByRole("link", { name: new RegExp(`^${name}`, "u") });
      return [...(link.firstElementChild?.children ?? [])];
    };
    const [title, excerpt] = lines("Confirm the room");
    expect(title?.textContent).toBe("Confirm the room");
    // The sender once, though the text opens with it.
    expect(excerpt?.textContent).toBe("Hélène — can you confirm the room?");
    const [, blank] = lines("Renew the domain");
    expect(blank?.textContent).toBe("\u00a0");
    expect(blank?.getAttribute("aria-hidden")).toBe("true");
  });

  it("selects the page, then offers every todo the view matches, and acts on those overlordd names", async () => {
    const page = todosPage(MANY, { band: OPEN });
    const matching = todosPage(MANY, { band: OPEN, limit: "1000" }).items;
    calls = serve({
      "GET /api/todos/ids": () =>
        matching.map((t) => ({
          id: t.id,
          level: t.level,
          postponed_until: t.postponed_until,
          state: t.state,
        })),
      "POST /api/todos/bulk": bulk,
    });
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    expect(bar.textContent).toContain(`${page.items.length} selected`);
    await userEvent.click(
      within(bar).getByRole("button", { name: `Select all ${page.total} todos` }),
    );
    expect(bar.textContent).toContain(`All ${page.total} selected`);
    await userEvent.click(within(bar).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(bulked()).toHaveLength(1));
    const open = matching.filter((t) => t.state !== "done").map((t) => t.id);
    expect(bulked().map((c) => c.body)).toEqual([{ action: "state", ids: open, state: "done" }]);
    expect(ran("state")).toEqual([]);
    expect(calls.some((c) => c.path === "/api/todos/ids")).toBe(true);
  });

  it.each(["untick", "Escape"])(
    "requires a new opt-in after %s and reselecting the page",
    async (edit) => {
      const rows = FEW.filter((t) => t.state !== "done").slice(0, 2);
      renderInbox(rows, SNAPSHOT, { total: rows.length + 1 });
      await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
      const bar = screen.getByRole("toolbar", { name: "Selection" });
      await userEvent.click(within(bar).getByRole("button", { name: "Select all 3 todos" }));
      if (edit === "untick") {
        const [box] = rowBoxes();
        if (box === undefined) throw new Error("Missing row");
        await userEvent.click(box);
        await userEvent.click(box);
      } else {
        await userEvent.keyboard("{Escape}");
        for (const box of rowBoxes()) await userEvent.click(box);
      }
      const selected = screen.getByRole("toolbar", { name: "Selection" });
      expect(within(selected).getByRole("button", { name: "Select all 3 todos" })).toBeTruthy();
      await userEvent.click(within(selected).getByRole("button", { name: "Done" }));
      await waitFor(() => expect(bulked()).toHaveLength(1));
      expect(bulked().map((c) => c.body)).toEqual([
        { action: "state", ids: rows.map((t) => t.id), state: "done" },
      ]);
      expect(calls.some((c) => c.path === "/api/todos/ids")).toBe(false);
    },
  );

  it("opens a todo's panel in place of the dock, Escape closes it, and its Postpone acts by a day", async () => {
    renderInbox();
    await userEvent.click(within(table()).getByText("Answer billing thread"));
    const panel = screen.getByRole("region", { name: "Answer billing thread" });
    expect(table()).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Answer billing thread" })).toBeNull(),
    );
    await userEvent.click(within(table()).getByText("Answer billing thread"));
    expect(panel).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Postpone" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "For 1 day" }));
    await waitFor(() =>
      expect(ran("postpone")).toEqual([
        {
          body: { window: "1d" },
          method: "POST",
          path: "/api/todos/F/postpone",
          query: { project: PROJECT },
        },
      ]),
    );
  });

  it("dates a commitment by when the user said it, never when it was recorded, with no stray committed line", async () => {
    const said = NOW / 1000 - 3 * 86_400;
    const base = FEW[0] as TodoListed;
    const made: TodoListed = {
      ...base,
      channel: "whatsapp",
      cited_ts: said,
      commitment: "made",
      created_ts: NOW / 1000 - 240,
      due_ts: null,
      followups: [],
      id: "M1",
      note: "committed",
      sources: [],
      state: "in_progress",
      title: "Buy the mattress",
    };
    renderInbox([made]);
    await userEvent.click(within(table()).getByText("Buy the mattress"));
    const panel = screen.getByRole("region", { name: "Buy the mattress" });
    const age = within(panel).getByText("you said 3d ago");
    await userEvent.hover(age);
    expect((await screen.findByRole("tooltip")).textContent).toMatch(/^You said .+ on WhatsApp$/);
    await userEvent.unhover(age);
    expect(within(panel).queryByText(/added/)).toBeNull();
    expect(within(panel).queryByText("committed")).toBeNull();
    expect(within(table()).getByText("3d ago")).toBeTruthy();
  });

  describe("a todo's panel facts", () => {
    const base = FEW[0] as TodoListed;
    const open = async (made: TodoListed) => {
      renderInbox([made]);
      await userEvent.click(within(table()).getByText(made.title));
      return screen.getByRole("region", { name: made.title });
    };
    const fact = (panel: HTMLElement, label: string): HTMLElement => {
      const dd = within(panel).getByText(label).nextElementSibling;
      if (!(dd instanceof HTMLElement)) {
        throw new Error(`no fact ${label}`);
      }
      return dd;
    };
    const written = (seconds: number) =>
      new Date(seconds * 1000).toLocaleString(LOCALE, {
        dateStyle: "medium",
        timeStyle: "short",
      });

    it("reads a todo postponed forever as forever, and one postponed to a time as that date", async () => {
      const until = NOW / 1000 + 5 * 86_400;
      await open({ ...base, postponed_until: null, state: "postponed" });
      expect(
        fact(screen.getByRole("region", { name: base.title }), "Postponed until").textContent,
      ).toBe("forever");
      cleanup();
      const panel = await open({ ...base, postponed_until: until, state: "postponed" });
      expect(fact(panel, "Postponed until").textContent).toBe(written(until));
    });

    it("says nothing of postponing while the todo is not postponed", async () => {
      const panel = await open(base);
      expect(within(panel).queryByText("Postponed until")).toBeNull();
    });

    it("names the message it cites by channel, sender and chat, dates it, and links to it in its service", async () => {
      const sent = NOW / 1000 - 3600;
      const panel = await open({
        ...base,
        sources: [
          {
            channel: "slack",
            chat: "#billing",
            msg_id: "m1",
            msg_ts: sent,
            permalink: "https://example.slack.com/archives/C1/p1",
            sender: "Dana",
          },
        ],
      });
      const message = fact(panel, "Message");
      expect(message.textContent).toContain("Slack · Dana · #billing");
      expect(message.textContent).toContain(written(sent));
      const link = within(message).getByRole("link", { name: /in Slack \(new tab\)$/u });
      expect(link.getAttribute("href")).toBe("https://example.slack.com/archives/C1/p1");
      expect(link.getAttribute("target")).toBe("_blank");
    });

    it("names the messages it cites, leaving out what a message does not say", async () => {
      const panel = await open({
        ...base,
        sources: [
          { channel: "slack", chat: null, msg_id: "a", msg_ts: null, permalink: null, sender: "" },
          {
            channel: "whatsapp",
            chat: "Family",
            msg_id: "b",
            msg_ts: null,
            permalink: null,
            sender: null,
          },
        ],
      });
      const messages = fact(panel, "Messages");
      const lines = within(messages).getAllByRole("listitem");
      expect(lines.map((l) => l.textContent)).toEqual(["Slack", "WhatsApp · Family"]);
      expect(within(messages).queryByRole("link")).toBeNull();
    });

    it("shows the ticket carrying the todo, linked to its session's chat", async () => {
      const panel = await open({ ...base, subjects: ["fix-login"] });
      const carried = fact(panel, "Task");
      expect(carried.textContent).toContain("Fix the login redirect");
      const link = within(carried).getByRole("link");
      expect(link.getAttribute("href")).toBe("/sessions/Ann");
    });
  });

  it("postpones a selection in one go, names the refused ones, and still undoes exactly the ones it moved", async () => {
    renderInbox();
    refusal = "locked";
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    expect(bar.textContent).toContain("2 selected");
    await userEvent.click(within(bar).getByRole("button", { name: "Postpone" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "For 1 week" }));
    await waitFor(() => expect(lastOfKind("success")).toBeDefined());
    const receipt = lastOfKind("success");
    const refused = /^1 of 2 postponed for 1 week; 1 refused \(([EF])\): locked$/u.exec(
      `${receipt?.title}; ${receipt?.body}`,
    )?.[1];
    expect(refused).toBeDefined();
    // A refusal, and the Undo beside it, stay until dismissed.
    expect(receipt?.undo?.ms).toBe(Number.POSITIVE_INFINITY);
    receipt?.undo?.run();
    await waitFor(() => expect(bulked()).toHaveLength(2));
    const other = refused === "E" ? "F" : "E";
    expect(bulked().map((c) => c.body)).toEqual([
      { action: "postpone", ids: expect.arrayContaining([other]), window: "1w" },
      { action: "undo", ids: [other] },
    ]);
    expect(ran("postpone")).toEqual([]);
    expect(ran("undo")).toEqual([]);
  });

  it("leaves a todo already in the target state alone, so Undo never takes back its earlier change", async () => {
    const [billing, domain] = FEW;
    if (billing === undefined || domain === undefined) {
      throw new Error("the fixture has two todos");
    }
    const done = { ...billing, state: "done" as const };
    const act = bulkAct({
      call: { action: "state", state: "done" },
      count: 2,
      project: PROJECT,
      same: (t) => t.state === "done",
      todos: [done, domain],
      verb: "done",
      vocab: {},
    });
    await act.run();
    expect(bulked().map((c) => c.body)).toEqual([
      { action: "state", ids: [domain.id], state: "done" },
    ]);
    const outcome = act.outcome?.();
    expect(outcome?.label).toBe("1 todo done; 1 already so");
    await outcome?.undo?.run();
    expect(bulked().map((c) => c.body)).toEqual([
      { action: "state", ids: [domain.id], state: "done" },
      { action: "undo", ids: [domain.id] },
    ]);
  });

  it("hands off at most 20 todos per call, as overlordd takes them, and Undo covers every one handed", async () => {
    const chosen = MANY.filter((t) => t.state !== "in_progress").slice(0, 25);
    const act = bulkAct({
      call: { action: "hand-off" },
      count: chosen.length,
      project: PROJECT,
      same: (t) => t.state === "in_progress",
      todos: chosen,
      verb: "sent",
      vocab: {},
    });
    await act.run();
    const sent = bulked().map((c) => zBulkBody.parse(c.body).ids);
    expect(sent.map((ids) => ids.length)).toEqual([20, 5]);
    expect(sent.flat()).toEqual(chosen.map((t) => t.id));
    await act.outcome?.().undo?.run();
    expect(zBulkBody.parse(bulked().at(-1)?.body)).toEqual({
      action: "undo",
      ids: chosen.map((t) => t.id),
    });
  });

  it("reads a call overlordd refused whole as every todo in it refused, in its words", async () => {
    calls = serve({
      "POST /api/todos/bulk": () => Response.json({ error: "too many actions" }, { status: 429 }),
    });
    const [billing, domain] = FEW;
    if (billing === undefined || domain === undefined) {
      throw new Error("the fixture has two todos");
    }
    const act = bulkAct({
      call: { action: "postpone", window: "1d" },
      count: 2,
      project: PROJECT,
      same: () => false,
      todos: [billing, domain],
      verb: "postponed",
      vocab: {},
    });
    await expect(act.run()).rejects.toThrow("all refused: too many actions");
    expect(bulked()).toHaveLength(1);
  });

  it("selects every row it was handed, and only those, so a page never selects what it has not loaded", async () => {
    const page = todosPage(MANY, { band: OPEN });
    renderInbox(page.items, SNAPSHOT, { counts: page.counts, total: page.total });
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    expect(screen.getByRole("toolbar", { name: "Selection" }).textContent).toContain(
      `${page.items.length} selected`,
    );
    const shown = rowBoxes().filter((box) => box.getAttribute("aria-checked") === "true").length;
    expect(shown).toBe(page.items.length);
    expect(shown).toBeLessThan(page.total);
  });

  it.each([
    { matching: false, refused: 0 },
    { matching: false, refused: 1 },
    { matching: true, refused: 1 },
    { matching: false, refused: 2 },
  ])("reports bulk Undo ($matching, $refused refused)", async ({ matching, refused }) => {
    const rows = matching ? FEW.slice(0, 1) : FEW;
    calls = serve({
      "GET /api/todos/ids": () =>
        FEW.map(({ id, level, postponed_until, state }) => ({ id, level, postponed_until, state })),
      "POST /api/todos/bulk": (call) => {
        const { action, ids } = zBulkBody.parse(call.body);
        return action === "undo"
          ? {
              results: ids.map((id, i) =>
                i < refused
                  ? { error: "locked", id, ok: false, status: 409 }
                  : { id, ok: true, todo: todo(id) },
              ),
            }
          : bulk(call);
      },
    });
    renderInbox(rows, SNAPSHOT, { total: FEW.length });
    for (const box of rowBoxes()) {
      await userEvent.click(box);
    }
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    if (matching) {
      await userEvent.click(within(bar).getByRole("button", { name: "Select all 2 todos" }));
    }
    await userEvent.click(within(bar).getByRole("button", { name: "Postpone" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "For 1 day" }));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "success", undo: expect.anything() }),
    );
    lastNotice()?.undo?.run();
    await waitFor(() => expect(bulked()).toHaveLength(2));
    const [moved, back] = bulked().map((c) => zBulkBody.parse(c.body));
    expect(moved).toMatchObject({ action: "postpone", window: "1d" });
    expect(back).toEqual({ action: "undo", ids: moved?.ids });
    const first = back?.ids[0];
    const expected =
      refused === 0
        ? { kind: "success", title: "2 todos put back" }
        : refused === 1
          ? { body: `1 refused (${first}): locked`, kind: "success", title: "1 of 2 put back" }
          : {
              body: "all refused: locked",
              kind: "error",
              title: "Couldn't undo the change to 2 todos",
            };
    await waitFor(() => expect(lastNotice()).toMatchObject(expected));
    expect(lastNotice()?.undo).toBeUndefined();
    expect(ran("postpone")).toEqual([]);
    expect(ran("undo")).toEqual([]);
  });

  it("selects every row on screen between two shift-clicked ones, the first included", async () => {
    renderInbox(todosPage(MANY).items);
    const boxes = rowBoxes();
    const [first, , , fourth] = boxes;
    if (first === undefined || fourth === undefined) {
      throw new Error("fewer than four rows on screen");
    }
    const user = userEvent.setup();
    await user.click(first);
    await user.keyboard("{Shift>}");
    await user.click(fourth);
    await user.keyboard("{/Shift}");
    expect(screen.getByRole("toolbar", { name: "Selection" }).textContent).toContain("4 selected");
    expect(boxes.slice(0, 4).every((box) => box.getAttribute("aria-checked") === "true")).toBe(
      true,
    );
  });

  it("marks seen the unseen todos it was handed, the ones a page before it left out untouched", async () => {
    renderInbox(todosPage(MANY).items);
    const unseenOnScreen = within(table()).queryAllByRole("link", {
      description: "Not seen yet",
    });
    expect(unseenOnScreen.length).toBeGreaterThan(1);
    expect(screen.getByRole("button", { name: `Mark ${unseenOnScreen.length} seen` })).toBeTruthy();
    await userEvent.click(
      screen.getByRole("button", { name: `Mark ${unseenOnScreen.length} seen` }),
    );
    await waitFor(() => expect(ran("seen")).toHaveLength(1));
    expect(zSeenBody.parse(ran("seen")[0]?.body).ids).toHaveLength(unseenOnScreen.length);
  });

  it("names what it counts, one todo as one, and offers New in the toolbar", () => {
    const one = FEW.find((t) => t.id === "F");
    if (one === undefined) {
      throw new Error("the fixture has todo F");
    }
    renderInbox([one]);
    // The toolbar's count beside + Filter is the request's, named, never a bare number read as a filter count.
    expect(screen.getByText("1 todo")).toBeTruthy();
    expect(screen.getByRole("button", { name: "New todo…" })).toBeTruthy();
    expect(screen.getByRole("columnheader", { name: /Priority/u })).toBeTruthy();
  });

  it("on a phone takes New todo off the header line, into the View menu's first row, where it still sends one", async () => {
    stubMatchMedia(true);
    renderInbox();
    // The header keeps the title its room: the toolbar's icons, the bell and the dock's button are the line's rest.
    expect(screen.queryByRole("button", { name: "New todo…" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const menu = await screen.findByRole("menu");
    await userEvent.click(within(menu).getByRole("menuitem", { name: "New todo…" }));
    expect(await screen.findByRole("dialog", { name: "New todo" })).toBeTruthy();
  });

  it("draws a source this build has no symbol for as a source mark, not an initial", () => {
    renderInbox();
    const mark = table().querySelector<HTMLElement>('[data-source="scout"]');
    expect(mark?.querySelector("svg")).toBeTruthy();
    expect(mark?.textContent).toBe("");
    expect(mark?.getAttribute("aria-label")).toBe("scout");
  });

  it("draws a todo's source as its service's logo, named by the source", () => {
    renderInbox();
    const marks = within(table()).getAllByRole("img", { name: "Slack" });
    expect(marks.length).toBeGreaterThan(0);
    expect(marks[0]?.querySelector("img")?.getAttribute("src")).toBe(slackLogo);
  });

  it("draws the icon the user uploaded for a source in place of its logo", async () => {
    const url = `/api/sources/slack/icon?project=${encodeURIComponent(PROJECT)}&v=0123456789abcdef`;
    serve({ "GET /api/sources/icons": () => ({ icons: [{ source: "slack", url }] }) });
    renderInbox();
    await waitFor(() =>
      expect(
        within(table())
          .getAllByRole("img", { name: "Slack" })[0]
          ?.querySelector("img")
          ?.getAttribute("src"),
      ).toBe(url),
    );
  });

  it("heads the carrying column with the workspace's word for a ticket", () => {
    // A todo carries a ticket: a column empty in every row hides itself.
    const carrying = FEW.map((t, i) => (i === 0 ? { ...t, subjects: ["fix-login"] } : t));
    renderInbox(carrying, { ...SNAPSHOT, vocab: { ticket: { many: "jobs", one: "job" } } });
    expect(screen.getByRole("columnheader", { name: /^Job/u })).toBeTruthy();
    expect(screen.queryByRole("columnheader", { name: /^Task/u })).toBeNull();
  });

  it("hides the carrying column while no todo carries a ticket", () => {
    renderInbox(FEW, { ...SNAPSHOT, vocab: { ticket: { many: "jobs", one: "job" } } });
    expect(screen.getByRole("columnheader", { name: /Priority/u })).toBeTruthy();
    expect(screen.queryByRole("columnheader", { name: /^Job/u })).toBeNull();
  });

  it("names each row's checkbox after its todo", async () => {
    renderInbox();
    await userEvent.click(
      within(table()).getByRole("checkbox", { name: "Select Answer billing thread" }),
    );
    expect(screen.getByRole("toolbar", { name: "Selection" }).textContent).toContain("1 selected");
    expect(
      within(table())
        .getByRole("checkbox", { name: "Select Renew the domain" })
        .getAttribute("aria-checked"),
    ).toBe("false");
  });

  it("draws a delegating todo's state with its word, and one state it does not know as that state, among the others", () => {
    const [first, second, ...rest] = FEW;
    if (first === undefined || second === undefined) {
      throw new Error("the fixture has two todos");
    }
    const delegating = { ...first, state: "delegating" } as unknown as TodoListed;
    const future = { ...second, state: "reviewing" } as unknown as TodoListed;
    renderInbox([delegating, future, ...rest]);
    expect(
      within(table()).getByRole("button", { name: `State of ${first.title}: delegating` }),
    ).toBeTruthy();
    expect(
      within(table()).getByRole("button", { name: `State of ${second.title}: reviewing` }),
    ).toBeTruthy();
    expect(rowBoxes()).toHaveLength(FEW.length);
  });

  it("with no todo at all says how to add one, in place of the table, and offers New todo there", () => {
    renderInbox([]);
    expect(screen.queryByRole("table", { name: "Messages" })).toBeNull();
    expect(screen.getByText("No todos yet")).toBeTruthy();
    expect(screen.getByText("overlord todo add")).toBeTruthy();
    // The header's and the empty state's.
    expect(screen.getAllByRole("button", { name: "New todo…" })).toHaveLength(2);
    expect(screen.getByRole("textbox", { name: "Search" })).toBeTruthy();
  });

  it("says a failed read in place of the table, never as an empty inbox, and still offers New todo", () => {
    renderInbox([], SNAPSHOT, { error: "overlordd answered 503", total: 0 });
    expect(screen.getByRole("alert").textContent).toBe(
      "Couldn't read the todos: overlordd answered 503",
    );
    expect(screen.queryByText("No todos yet")).toBeNull();
    expect(screen.queryByRole("table", { name: "Messages" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Search" })).toBeNull();
    expect(screen.getAllByRole("button", { name: "New todo…" })).toHaveLength(1);
  });

  it("with a todo's panel open, j opens the next row and k the one before", async () => {
    renderInbox();
    const titles = rowBoxes().map((box) =>
      (box.getAttribute("aria-label") ?? "").replace(/^Select /u, ""),
    );
    const [first = "", second = ""] = titles;
    await userEvent.click(within(table()).getByText(first));
    expect(screen.getByRole("region", { name: first })).toBeTruthy();
    await userEvent.keyboard("j");
    expect(await screen.findByRole("region", { name: second })).toBeTruthy();
    await userEvent.keyboard("k");
    expect(await screen.findByRole("region", { name: first })).toBeTruthy();
  });

  it("with nothing to act on says so, and offers no Reset while on the default", () => {
    const closed = FEW.map((t) => ({ ...t, band: "closed" as const }));
    renderInbox([], SNAPSHOT, { counts: todosCounts(closed), total: 0 });
    expect(screen.queryByRole("table", { name: "Messages" })).toBeNull();
    expect(screen.getByText("Nothing to act on")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Reset/u })).toBeNull();
    expect(screen.getByText(`0 todos · ${closed.length} closed hidden`)).toBeTruthy();
    expect(screen.queryByRole("navigation", { name: "Pages" })).toBeNull();
  });
});

describe("the view button", () => {
  it("is not lit on the default view, which holds its own order, and does not claim a sort", () => {
    renderInbox();
    expect(screen.getByRole("button", { name: "View" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^View, / })).toBeNull();
  });
});

describe("a row's actions", () => {
  const TITLE = "Answer billing thread";
  /** The row's title in the table; null once the row left it. */
  const rowTitle = () => within(table()).queryByText(TITLE);
  /** Opens the row's `⋯` menu and returns it. */
  async function menu(): Promise<HTMLElement> {
    await userEvent.click(within(table()).getByRole("button", { name: `Actions for ${TITLE}` }));
    return screen.findByRole("menu");
  }
  /** An entry's words as a sighted mouse user reads them: its touch-screen description (aria-hidden) left out. */
  function shownText(el: Element | null): string {
    const copy = el?.cloneNode(true);
    if (!(copy instanceof Element)) {
      return "";
    }
    for (const hidden of copy.querySelectorAll("[aria-hidden='true']")) {
      hidden.remove();
    }
    return copy.textContent ?? "";
  }
  /** The row's todo, as the fixture has it, changed by `patch`, among the others. */
  function withRow(patch: Partial<TodoListed>): TodoListed[] {
    return FEW.map((t) => (t.title === TITLE ? { ...t, ...patch } : t));
  }

  it("draws one always-visible ⋯ per row, whose menu lists Actions then the marks in order", async () => {
    renderInbox();
    expect(within(table()).queryByRole("button", { name: `Mark as noise: ${TITLE}` })).toBeNull();
    const open = await menu();
    expect(within(open).getByText("Actions")).toBeTruthy();
    expect(within(open).getAllByRole("menuitem").map(shownText)).toEqual([
      "Hand off",
      "Postpone",
      "Done",
      "Cancelled",
      "Stale",
      "Noise",
    ]);
    expect(within(open).getAllByRole("separator")).toHaveLength(1);
    const done = within(open).getByRole("menuitem", { name: "Done" });
    const cancelled = within(open).getByRole("menuitem", { name: "Cancelled" });
    expect(done.dataset.variant).toBe("success");
    expect(cancelled.dataset.variant).toBe("destructive");
  });

  it.each([
    ["done", "Done"],
    ["cancelled", "Cancelled"],
    ["stale", "Stale"],
    ["noise", "Noise"],
  ])("closes the todo as %s and its row leaves the page at once", async (state, name) => {
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name }));
    expect(rowTitle()).toBeNull();
    await waitFor(() =>
      expect(ran("state")).toEqual([
        {
          body: { state },
          method: "POST",
          path: "/api/todos/F/state",
          query: { project: PROJECT },
        },
      ]),
    );
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: TITLE,
        kind: "success",
        title: `Marked ${state}`,
        undo: { ms: 6000 },
      }),
    );
  });

  it("hands the keyboard to the same control in the row that takes its place", async () => {
    renderInbox();
    const actions = () =>
      within(table())
        .getAllByRole("button", { name: /^Actions for / })
        .map((b) => b.getAttribute("aria-label"));
    const before = actions();
    const at = before.indexOf(`Actions for ${TITLE}`);
    const next = before[at + 1];
    expect(next).toBeDefined();
    within(table())
      .getByRole("button", { name: `Actions for ${TITLE}` })
      .focus();
    await userEvent.keyboard("{Enter}");
    await userEvent.click(
      within(await screen.findByRole("menu")).getByRole("menuitem", { name: "Done" }),
    );
    expect(rowTitle()).toBeNull();
    expect(document.activeElement?.getAttribute("aria-label")).toBe(next);
  });

  it("brings the row back when overlordd refuses the mark", async () => {
    calls = serve({
      "POST /api/todos/:id/state": () => Response.json({ error: "locked" }, { status: 409 }),
    });
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Noise" }));
    await waitFor(() => expect(ran("state")).toHaveLength(1));
    expect(await within(table()).findByText(TITLE)).toBeTruthy();
  });

  it("Undo on the receipt puts the todo back and its row returns", async () => {
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Done" }));
    expect(rowTitle()).toBeNull();
    await waitFor(() => expect(lastOfKind("success")).toBeDefined());
    lastOfKind("success")?.undo?.run();
    await waitFor(() => expect(ran("undo").map((c) => c.path)).toEqual(["/api/todos/F/undo"]));
    expect(await within(table()).findByText(TITLE)).toBeTruthy();
  });

  it.each([
    ["For 1 hour", "1h"],
    ["For 1 day", "1d"],
    ["For 1 week", "1w"],
    ["For 1 month", "1m"],
    ["Forever", "forever"],
  ])("postpones %s from Postpone's submenu, and the row leaves the page", async (name, window) => {
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Postpone" }));
    await userEvent.click(await screen.findByRole("menuitem", { name }));
    await waitFor(() =>
      expect(ran("postpone")).toEqual([
        {
          body: { window },
          method: "POST",
          path: "/api/todos/F/postpone",
          query: { project: PROJECT },
        },
      ]),
    );
    expect(rowTitle()).toBeNull();
  });

  it("hands the todo off to the main session and keeps its row: the main session has it in hand", async () => {
    calls = serve({
      "POST /api/todos/:id/hand-off": ({ params }) => ({ state: "in_progress", todo: params.id }),
    });
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Hand off" }));
    await waitFor(() => expect(calls.map((c) => c.path)).toContain("/api/todos/F/hand-off"));
    expect(rowTitle()).toBeTruthy();
    // One row's hand-off is undone at once or not at all: its Undo bar expires instead of piling up.
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "success", undo: { ms: 6000 } }),
    );
    expect(lastNotice()?.body).toContain(TITLE);
  });

  it("disables what wouldn't change anything, and its tooltip says why", async () => {
    renderInbox(withRow({ note: "sent to the lead", state: "in_progress" }));
    const handOff = within(await menu()).getByRole("menuitem", { name: "Hand off" });
    expect(handOff.getAttribute("aria-disabled")).toBe("true");
    await userEvent.hover(handOff);
    expect(await screen.findByText(/^Already with the Lead/u, {}, { timeout: 2000 })).toBeTruthy();
    await userEvent.click(handOff);
    expect(calls.map((c) => c.path)).not.toContain("/api/todos/F/hand-off");
  });

  it("disables the mark the todo is already in, and Forever once postponed forever", async () => {
    renderInbox(withRow({ postponed_until: null, state: "postponed" }));
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Postpone" }));
    const forever = await screen.findByRole("menuitem", { name: "Forever" });
    expect(forever.getAttribute("aria-disabled")).toBe("true");
    expect(
      screen.getByRole("menuitem", { name: "For 1 day" }).getAttribute("aria-disabled"),
    ).toBeNull();
    cleanup();
    renderInbox(withRow({ state: "stale" }));
    const open = await menu();
    expect(
      within(open).getByRole("menuitem", { name: "Stale" }).getAttribute("aria-disabled"),
    ).toBe("true");
    expect(
      within(open).getByRole("menuitem", { name: "Done" }).getAttribute("aria-disabled"),
    ).toBeNull();
  });

  it("explains an entry after a second's hover, not before", async () => {
    renderInbox();
    await userEvent.hover(within(await menu()).getByRole("menuitem", { name: "Noise" }));
    const tip = /^The scout was wrong: never a real todo/u;
    await new Promise((resolve) => setTimeout(resolve, 500));
    // A touch screen's line under the entry says it too, out of the accessibility tree: the tooltip is what shows here.
    const ignore = "[aria-hidden='true'], [aria-hidden='true'] *, script, style";
    expect(screen.queryByText(tip, { ignore })).toBeNull();
    expect(await screen.findByText(tip, { ignore }, { timeout: 2000 })).toBeTruthy();
  });

  it("works from the keyboard: Enter opens, arrows move, Escape closes and gives focus back", async () => {
    renderInbox();
    const user = userEvent.setup();
    // The row's controls in order: its title, its priority, its state, then its actions.
    within(table())
      .getByRole("button", { name: new RegExp(`^State of ${TITLE}`, "u") })
      .focus();
    await user.tab();
    const trigger = within(table()).getByRole("button", { name: `Actions for ${TITLE}` });
    expect(document.activeElement).toBe(trigger);
    await user.keyboard("{Enter}");
    await screen.findByRole("menu");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(document.activeElement).toBe(trigger);
    await user.keyboard(" ");
    await screen.findByRole("menu");
    await waitFor(() => expect(shownText(document.activeElement)).toBe("Hand off"));
    // Postpone, Done, Cancelled, Stale, Noise.
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}");
    expect(shownText(document.activeElement)).toBe("Noise");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(ran("state")[0]?.body).toEqual({ state: "noise" }));
  });

  it("opens the same menu on a phone", async () => {
    stubMatchMedia(true);
    renderInbox();
    await userEvent.click(within(await menu()).getByRole("menuitem", { name: "Noise" }));
    await waitFor(() => expect(ran("state")[0]?.body).toEqual({ state: "noise" }));
  });

  it("offers Undo in the panel only once the todo has changed, never greyed out with nothing to put back", async () => {
    const [first] = FEW;
    if (first === undefined) {
      throw new Error("no todo");
    }
    renderInbox([{ ...first, state: "new", state_ts: first.created_ts }]);
    await userEvent.click(within(table()).getByText(first.title));
    await screen.findByRole("region", { name: "Todo actions" });
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("offers Undo in the panel for a todo that has changed state", async () => {
    const [first] = FEW;
    if (first === undefined) {
      throw new Error("no todo");
    }
    renderInbox([{ ...first, state: "ask", state_ts: first.created_ts + 1 }]);
    await userEvent.click(within(table()).getByText(first.title));
    await screen.findByRole("region", { name: "Todo actions" });
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  });

  it("draws the same two groups, in the same order, in the side panel and the selection bar", async () => {
    renderInbox();
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    const names = (group: HTMLElement) =>
      within(group)
        .getAllByRole("button")
        .map((b) => b.textContent);
    expect(names(within(bar).getByRole("group", { name: "Actions" }))).toEqual([
      "Hand off",
      "Postpone",
    ]);
    expect(names(within(bar).getByRole("group", { name: "Mark as" }))).toEqual([
      "Done",
      "Cancelled",
      "Stale",
      "Noise",
    ]);
    await userEvent.click(within(bar).getByRole("button", { name: "Clear" }));
    await userEvent.click(within(table()).getByText(TITLE));
    const panel = await screen.findByRole("region", { name: "Todo actions" });
    expect(names(within(panel).getByRole("group", { name: "Actions" }))).toEqual([
      "Hand off",
      "Postpone",
      "Investigate",
    ]);
    expect(names(within(panel).getByRole("group", { name: "Mark as" }))).toEqual([
      "Done",
      "Cancelled",
      "Stale",
      "Noise",
      "More",
    ]);
  });

  it("hands a selection off to the main session in one call", async () => {
    calls = serve({ "POST /api/todos/bulk": bulk });
    renderInbox();
    await userEvent.click(within(table()).getByRole("checkbox", { name: `Select ${TITLE}` }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "Hand off" }));
    await waitFor(() =>
      expect(bulked().map((c) => c.body)).toEqual([{ action: "hand-off", ids: ["F"] }]),
    );
  });

  it("marks a selection as noise from the selection bar, in one call", async () => {
    renderInbox();
    await userEvent.click(within(table()).getByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "Noise" }));
    await waitFor(() => expect(bulked()).toHaveLength(1));
    expect(bulked()[0]?.body).toEqual({
      action: "state",
      ids: expect.arrayContaining(FEW.map((t) => t.id)),
      state: "noise",
    });
    expect(ran("state")).toEqual([]);
  });
});

describe("a prompt before an action", () => {
  it.each([
    ["ask", /^needs an answer/iu],
    ["error", /^error/iu],
  ] as const)(
    "asks for a reason before it marks a todo %s, and sends it with the state",
    async (state, item) => {
      renderInbox();
      await userEvent.click(within(table()).getByText("Answer billing thread"));
      await userEvent.click(screen.getByRole("button", { name: "More" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: item }));
      const dialog = await screen.findByRole("dialog");
      const mark = within(dialog).getByRole("button", { name: "Mark" });
      await userEvent.click(mark);
      expect(within(dialog).getByText("Reason can't be empty.")).toBeTruthy();
      expect(ran("state")).toEqual([]);
      await userEvent.type(within(dialog).getByLabelText(/^Reason/u), "  which figures?  ");
      await userEvent.click(mark);
      await waitFor(() =>
        expect(ran("state").map((c) => [c.path, c.body])).toEqual([
          ["/api/todos/F/state", { note: "which figures?", state }],
        ]),
      );
    },
  );

  it("marks a todo in progress at once, with no reason asked", async () => {
    renderInbox();
    await userEvent.click(within(table()).getByText("Answer billing thread"));
    await userEvent.click(screen.getByRole("button", { name: "More" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: /in progress/iu }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() =>
      expect(ran("state").map((c) => c.body)).toEqual([{ state: "in_progress" }]),
    );
  });

  it("refuses to send a new todo with empty fields, saying which and focusing the first", async () => {
    renderInbox();
    await userEvent.click(screen.getByRole("button", { name: "New todo…" }));
    const dialog = await screen.findByRole("dialog", { name: "New todo" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Send" }));
    const title = within(dialog).getByLabelText(/^Title/u);
    expect(within(dialog).getByText("Title can't be empty.")).toBeTruthy();
    expect(within(dialog).getByText("Text can't be empty.")).toBeTruthy();
    expect(title.getAttribute("aria-invalid")).toBe("true");
    expect(document.activeElement).toBe(title);
    expect(ran("send")).toEqual([]);
  });

  it("sends a filled-in todo and closes", async () => {
    renderInbox();
    await userEvent.click(screen.getByRole("button", { name: "New todo…" }));
    const dialog = await screen.findByRole("dialog", { name: "New todo" });
    await userEvent.type(within(dialog).getByLabelText(/^Title/u), "Call the bank");
    await userEvent.type(within(dialog).getByLabelText(/^Text/u), "About the card");
    await userEvent.click(within(dialog).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() =>
      expect(ran("send").map((c) => c.body)).toEqual([
        { text: "About the card", title: "Call the bank" },
      ]),
    );
  });

  it("sends nothing when cancelled", async () => {
    renderInbox();
    await userEvent.click(screen.getByRole("button", { name: "New todo…" }));
    const dialog = await screen.findByRole("dialog", { name: "New todo" });
    await userEvent.type(within(dialog).getByLabelText(/^Title/u), "Call the bank");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(ran("send")).toEqual([]);
  });

  it("cancels a selection at once, as a row does", async () => {
    renderInbox();
    await userEvent.click(
      within(table()).getByRole("checkbox", { name: "Select Answer billing thread" }),
    );
    const bar = screen.getByRole("toolbar", { name: "Selection" });
    await userEvent.click(within(bar).getByRole("button", { name: "Cancelled" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() =>
      expect(bulked().map((c) => c.body)).toEqual([
        { action: "state", ids: ["F"], state: "cancelled" },
      ]),
    );
  });
});
