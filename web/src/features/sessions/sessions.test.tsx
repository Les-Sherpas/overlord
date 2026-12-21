import type { Snapshot } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { fromToggle, readView, writeView } from "@overlord/core/table/view";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { getReaderRequest } from "@/features/dock/readerRequests";
import { setSingleKeys } from "@/lib/keys";
import { lastNotice } from "@/test/notices";
import type { TasksMode } from "./graph/graphStore";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

const PROJECT = "/test/workspace";
/** The fixture's own clock (`T0 + 20` of the suite it was captured from), so every "ago" is stable. */
const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);

/** The fixture with `patch` applied to the status session `name`. */
function withStatus(name: string, patch: Record<string, unknown>): Snapshot {
  return snapshotOf({
    ...fixture,
    status: {
      ...fixture.status,
      sessions: fixture.status.sessions.map((s) => (s.name === name ? { ...s, ...patch } : s)),
    },
  });
}

/** The fixture with `patch` applied to the table session `name`. */
function withSession(name: string, patch: Record<string, unknown>): Snapshot {
  const table = fixture.table as unknown as { sessions: Record<string, unknown>[] };
  return snapshotOf({
    ...fixture,
    table: {
      ...table,
      sessions: table.sessions.map((s) => (s.name === name ? { ...s, ...patch } : s)),
    },
  });
}

/** The reader's choice to show every column, the ID the table starts without. */
function showIds() {
  window.localStorage.setItem("workspace.table.tasks.hidden", "[]");
}

let calls: Call[] = [];
/** The refusal overlordd answers the next take-off with, once. */
let refusal: string | null = null;

beforeEach(() => {
  window.localStorage.clear();
  refusal = null;
  calls = serve({
    "POST /api/alerts/:id/dismiss": ({ params }) => ({ dismissed: params.id }),
    "POST /api/sessions/:id/model": (received) => ({
      model:
        typeof received.body === "object" && received.body !== null && "model" in received.body
          ? received.body.model
          : null,
      session: received.params.id,
    }),
    "POST /api/sessions/:id/prompt": ({ params }) => ({ prompted: true, session: params.id }),
    "POST /api/tickets/:slug/deallocate": ({ params }) => {
      if (refusal === null) {
        const held = fixture.table.subjects.find((s) => s.slug === params.slug);
        return { ...held, home: null, pane: null, session: null, tab: null };
      }
      const error = refusal;
      refusal = null;
      return Response.json({ error }, { status: 409 });
    },
    "POST /api/tickets/:slug/delete": ({ params }) => ({ removed: params.slug }),
  });
});

/** The page with its view and open ticket held in state, as the route holds them in the URL. */
function Harness({
  snapshot,
  open,
  mode,
}: {
  readonly snapshot: Snapshot;
  readonly open: (link: unknown) => void;
  /** The view the route asks for (its URL or the stored preference); null, the page offers no Graph view. */
  readonly mode: TasksMode | null;
}) {
  const [view, setView] = useState(TICKETS_VIEW);
  const [shown, setShown] = useState<string | null>(null);
  const [current, setMode] = useState<TasksMode>(mode ?? "table");
  return (
    <TicketsPage
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
      {...(mode === null ? {} : { mode: current, onMode: setMode })}
      now={NOW}
      readAt={NOW}
      onView={setView}
      open={open}
      project={PROJECT}
      show={setShown}
      shown={shown}
      snapshot={snapshot}
      view={view}
    />
  );
}

function renderPanel(snapshot: Snapshot = SNAPSHOT, mode: TasksMode | null = null) {
  const open = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  // The snapshot the shell keeps in the cache, as the shell keeps it.
  client.setQueryData(snapshotQuery(PROJECT).queryKey, snapshot);
  const page = (s: Snapshot) => (
    <QueryClientProvider client={client}>
      <SidebarProvider>
        <div id="page">
          <Harness mode={mode} open={open} snapshot={s} />
        </div>
      </SidebarProvider>
    </QueryClientProvider>
  );
  const { rerender } = render(page(snapshot));
  return { open, rerender: (s: Snapshot) => rerender(page(s)) };
}

/** The fixture's vocabulary calls tickets tasks. */
function table(): HTMLElement {
  return screen.getByRole("table", { name: "Tasks" });
}

function rowOf(text: string): HTMLElement {
  const row = within(table()).getByText(text).closest("tr");
  if (row === null) {
    throw new Error(`${text} has no row`);
  }
  return row;
}

/** Each body row's first line of text: a group's label, a ticket's title. */
function lines(): string[] {
  return within(table())
    .getAllByRole("row")
    .slice(1)
    .map((r) => r.querySelector("button[aria-expanded], .font-medium")?.textContent ?? "");
}

/** The fixture with the open ticket `slug` held by the main session. */
function heldByMain(slug: string): Snapshot {
  const subjects = fixture.table.subjects.map((s) =>
    s.slug === slug ? { ...s, session: "Lead" } : s,
  );
  return snapshotOf({ ...fixture, table: { ...fixture.table, subjects } });
}

describe("the Tasks page's Graph view behind its experimental flag", () => {
  const graphFlag = (on: boolean) =>
    snapshotOf({ ...fixture, sections: { ...fixture.sections, graph: on } });

  it("hides the Table | Graph switch and draws the table while the flag is off, though the route asks for Graph", () => {
    renderPanel(graphFlag(false), "graph");
    expect(screen.queryByRole("group", { name: "View" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Graph" })).toBeNull();
    expect(table()).toBeTruthy();
    expect(screen.queryByLabelText(/^Graph of /u)).toBeNull();
  });

  it("treats a snapshot without the flag as off", () => {
    expect("graph" in fixture.sections).toBe(false);
    renderPanel(SNAPSHOT, "graph");
    expect(screen.queryByRole("button", { name: "Graph" })).toBeNull();
    expect(table()).toBeTruthy();
  });

  it("offers the switch and draws the Graph the route asks for while the flag is on", async () => {
    renderPanel(graphFlag(true), "graph");
    expect(screen.getByRole("button", { name: "Graph" })).toBeTruthy();
    expect(screen.getByLabelText(/^Graph of /u)).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Tasks" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Table" }));
    expect(table()).toBeTruthy();
  });
});

describe("the Tasks page", () => {
  it("lists the tickets flat, open ones first by what needs the eye, the closed ones folded", () => {
    renderPanel();
    expect(lines()).toEqual([
      "Open tasks3",
      "Bust the asset cache",
      "Fix the login redirect",
      "Sweep the README",
      "Closed tasks1",
    ]);
    expect(
      within(rowOf("Fix the login redirect")).getByRole("img", { name: "Session: Working" }),
    ).toBeTruthy();
    expect(
      within(rowOf("Bust the asset cache")).getByRole("img", { name: "Session: Idle" }),
    ).toBeTruthy();
    expect(
      within(rowOf("Sweep the README")).getByRole("img", { name: "Session: No session" }),
    ).toBeTruthy();
    expect(within(table()).queryByText("Tidy the log rotation")).toBeNull();
  });

  it("never draws a session: no session row, no session's name, not even the main session's", () => {
    renderPanel(
      snapshotOf({
        ...withSession("Bob", { retired: "2027-01-15T08:00:05Z" }),
        status: { ...fixture.status, main_bound: true },
      }),
    );
    const text = table().textContent ?? "";
    for (const name of ["Lead", "Ann", "Bob", "Cy", "Owl", "Agents", "No agent"]) {
      expect(text).not.toContain(name);
    }
    expect(text).not.toMatch(/Overseeing|scaling in|unsafe command|idle/iu);
  });

  it("leaves out the main session's own work: it holds no task", () => {
    renderPanel(heldByMain("docs-sweep"));
    expect(within(table()).queryByText("Sweep the README")).toBeNull();
    expect(lines()[0]).toBe("Open tasks2");
  });

  it("counts the tickets beside + Filter", () => {
    renderPanel();
    expect(screen.getAllByText((_, el) => el?.textContent === "4 tasks").length).toBeGreaterThan(0);
  });

  it("says a closed task's age counts from its close, and an open one's does not", async () => {
    renderPanel();
    await userEvent.click(within(table()).getByRole("button", { name: /^Closed tasks/u }));
    expect(rowOf("Tidy the log rotation").textContent).toMatch(/closed \d+\w/u);
    expect(rowOf("Bust the asset cache").textContent).not.toMatch(/closed \d+\w/u);
  });

  it("unfolds the closed tickets on their group's toggle", async () => {
    renderPanel();
    await userEvent.click(within(table()).getByRole("button", { name: /^Closed tasks/u }));
    expect(within(rowOf("Tidy the log rotation")).queryByRole("img")).toBeNull();
  });

  it("lists the closed tickets newest first", async () => {
    const closed = (slug: string, title: string, at: string) => ({
      ...fixture.table.subjects.find((s) => s.slug === "tidy-logs"),
      closed: at,
      slug,
      title,
    });
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: [
            ...fixture.table.subjects.filter((s) => s.closed === null),
            closed("older", "Closed long ago", "2027-01-14T08:00:00Z"),
            closed("newest", "Closed just now", "2027-01-15T09:00:00Z"),
            closed("middle", "Closed yesterday", "2027-01-15T08:00:00Z"),
          ],
        },
      }),
    );
    await userEvent.click(within(table()).getByRole("button", { name: /^Closed tasks/u }));
    expect(lines().slice(-4)).toEqual([
      "Closed tasks3",
      "Closed just now",
      "Closed yesterday",
      "Closed long ago",
    ]);
  });

  it("draws the merge train a ticket's pull request is in, and nothing for a ticket in no train", () => {
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "fix-login"
              ? { ...s, pr: { number: 42, url: "https://github.com/o/r/pull/42" }, train: 20 }
              : s,
          ),
        },
      }),
    );
    const rows = within(table());
    expect(rows.getByRole("columnheader", { name: /^Merge train/u })).toBeTruthy();
    expect(within(rowOf("Fix the login redirect")).getByText("#20")).toBeTruthy();
    // A ticket in no train draws no value: no dash that could read as an id.
    expect(within(rowOf("Sweep the README")).queryByText(/^#/u)).toBeNull();
  });

  it("draws one chip per pull request, in any repository: linked when its URL is known, a pending one by its branch", () => {
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "fix-login"
              ? {
                  ...s,
                  links: [
                    ...s.links,
                    { ...s.links[0], link: 99, pr: 7, repo: "acme/front", slot: null, url: null },
                  ],
                }
              : s,
          ),
        },
      }),
    );
    const row = within(rowOf("Fix the login redirect"));
    const link = row.getByRole("link", { name: "pull request #1077(opens in a new tab)" });
    expect(link.getAttribute("href")).toBe("https://github.com/les-sherpas/overlord/pull/1077");
    expect(link.getAttribute("target")).toBe("_blank");
    expect(row.getByText("overlord")).toBeTruthy();
    // The slot is an outline tag that says "slot", never a second link-like `#NNN` beside the pull request's.
    const slot = row.getByRole("button", { name: "Copy merge slot #88" });
    const tag = slot.querySelector('[data-slot="merge-slot"]');
    expect(tag?.getAttribute("data-tone")).toBe("outline");
    expect(tag?.textContent).toBe("slotmerge slot #88");
    expect(link.closest('[data-slot="merge-slot"]')).toBeNull();
    expect(link.querySelector('[data-slot="merge-slot"]')).toBeNull();
    expect(
      row.getByText(
        "overlord #1077 open · merge slot #88 called to merge · self-review: 2 open · CI 11 passed, 1 pending, 1 failed",
      ),
    ).toBeTruthy();
    expect(row.getByText("front")).toBeTruthy();
    expect(row.getByText("#7").textContent).toBe("pull request #7");
    expect(row.queryByRole("link", { name: /#7/u })).toBeNull();
    expect(within(rowOf("Bust the asset cache")).getByText("fix/cache-bust")).toBeTruthy();
    expect(within(rowOf("Sweep the README")).getByText("No pull request planned")).toBeTruthy();
  });

  it("shows a pull request's running or failed checks under the status chip, and only the chip once they pass", () => {
    const run = (name: string, state: string) => ({
      finished: state === "running" ? null : 1_800_000_010,
      name,
      started: 1_800_000_000,
      state,
      usual: null,
    });
    const withRuns = (runs: unknown[]) =>
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "cache-bust"
              ? {
                  ...s,
                  links: [
                    {
                      ...s.links[0],
                      checks: { fail: [], head: "h1", ignored: 0, pass: 0, pending: 0, runs },
                      pr: 117,
                      state: "open",
                    },
                  ],
                }
              : s,
          ),
        },
      });
    renderPanel(withRuns([run("lint", "passed"), run("rust", "running")]));
    let row = within(rowOf("Bust the asset cache"));
    const progress = row.getByRole("button", { name: /^overlord #117/u });
    expect(progress.getAttribute("aria-label")).toContain(
      "branch CI · CI 1/2 done · 1 passed, 1 running",
    );
    expect(progress.textContent).toContain("1/2");
    const chip = row.getByLabelText("Waiting on merge");
    expect(chip.compareDocumentPosition(progress) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    cleanup();
    renderPanel(withRuns([run("lint", "failed"), run("rust", "running")]));
    row = within(rowOf("Bust the asset cache"));
    expect(row.getByRole("button", { name: /CI 1\/2 done/u }).textContent).toContain("lint failed");
    cleanup();
    renderPanel(withRuns([run("lint", "passed"), run("rust", "passed")]));
    row = within(rowOf("Bust the asset cache"));
    expect(row.getByLabelText("Waiting on merge")).toBeTruthy();
    expect(row.queryByRole("button", { name: /CI \d+\/\d+ done/u })).toBeNull();
  });

  it("draws no CI bar for a pull request closed without merging and reads it as closed, while an open one beside it keeps its bar", () => {
    const run = (name: string, state: string) => ({
      finished: null,
      name,
      started: state === "queued" ? null : Math.floor(Date.now() / 1000) - 60,
      state,
      usual: null,
    });
    const checks = (runs: unknown[]) => ({
      fail: [],
      head: "h1",
      ignored: 0,
      pass: 0,
      pending: runs.length,
      runs,
    });
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "cache-bust"
              ? {
                  ...s,
                  links: [
                    {
                      ...s.links[0],
                      checks: checks([run("lint", "queued"), run("rust", "queued")]),
                      link: 70,
                      pr: 6352,
                      state: "closed",
                    },
                    {
                      ...s.links[0],
                      checks: checks([run("lint", "running")]),
                      link: 71,
                      pr: 6360,
                      state: "open",
                    },
                  ],
                }
              : s,
          ),
        },
      }),
    );
    const row = within(rowOf("Bust the asset cache"));
    const bars = row.getAllByRole("button", { name: /CI \d+\/\d+ done/u });
    expect(bars).toHaveLength(1);
    expect(bars[0]?.getAttribute("aria-label")).toContain("#6360");
    expect(row.queryByRole("button", { name: /#6352.*CI/u })).toBeNull();
    expect(row.getByText("closed")).toBeTruthy();
    expect(row.getByText(/overlord #6352 closed without merging$/u)).toBeTruthy();
  });

  it("draws a ticket's main CI and queue build under its branch CI, told apart by label", () => {
    const run = (name: string, state: string) => ({
      finished: null,
      name,
      started: Math.floor(Date.now() / 1000) - 60,
      state,
      usual: null,
    });
    const checks = (runs: unknown[]) => ({
      fail: [],
      head: "h1",
      ignored: 0,
      pass: 0,
      pending: runs.length,
      runs,
    });
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "cache-bust"
              ? {
                  ...s,
                  links: [
                    {
                      ...s.links[0],
                      checks: checks([run("lint", "running")]),
                      pr: 117,
                      state: "merged",
                      trunk: [
                        {
                          checks: checks([run("main / rust", "running")]),
                          kind: "main",
                          sha: "m1",
                        },
                        {
                          checks: checks([run("main / rust", "running")]),
                          kind: "queue",
                          sha: "q1",
                        },
                      ],
                    },
                  ],
                }
              : s,
          ),
        },
      }),
    );
    const row = within(rowOf("Bust the asset cache"));
    const bars = row.getAllByRole("button", { name: /CI 0\/1 done/u });
    expect(bars.map((bar) => bar.getAttribute("data-kind"))).toEqual(["branch", "main", "queue"]);
    expect(bars.map((bar) => bar.querySelector('[data-slot="ci-kind"]')?.textContent)).toEqual([
      "branch CI",
      "main CI",
      "queue build",
    ]);
  });

  it("lists a ticket's pull requests in its panel, every failed check with its step and log", async () => {
    renderPanel();
    await userEvent.click(within(table()).getByText("Fix the login redirect"));
    const links = within(screen.getByRole("region", { name: "Pull requests" }));
    expect(
      links.getByRole("link", { name: "Pull request overlord #1077(opens in a new tab)" }),
    ).toBeTruthy();
    // The slot's line: its tag and state drawn, the sentence for a screen reader.
    const slotLine = links.getByText("Merge slot #88 called to merge").parentElement;
    const slotTag = slotLine?.querySelector('[data-slot="merge-slot"]');
    expect(slotTag?.getAttribute("data-tone")).toBe("outline");
    expect(slotTag?.closest('[aria-hidden="true"]')).toBeTruthy();
    expect(slotLine?.querySelector("a")).toBeNull();
    expect(links.getByText("self-review: 2 open")).toBeTruthy();
    expect(
      links.getByRole("button", {
        name: "branch CI · CI 12/13 done · 11 passed, 1 failed, 1 running",
      }),
    ).toBeTruthy();
    expect(links.getByText("2 ignored")).toBeTruthy();
    const failed = within(links.getByRole("list", { name: "Failed checks of overlord #1077" }));
    expect(
      failed.getByRole("link", { name: "linux-rust(opens in a new tab)" }).getAttribute("href"),
    ).toBe("https://ci.example/repos/1/pipeline/412");
    expect(failed.getByText("linux-rust/test")).toBeTruthy();
    expect(failed.getByText(/assertion failed: guard ran before the cookie/u).tagName).toBe("PRE");
    expect(links.queryByText("Every pull request merged.")).toBeNull();
  });

  it("says in the panel when every pull request of a ticket merged, and when none is planned", async () => {
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map((s) =>
            s.slug === "cache-bust"
              ? { ...s, all_merged: true, links: fixture.table.subjects[3]?.links }
              : s,
          ),
        },
      }),
    );
    await userEvent.click(within(table()).getByText("Bust the asset cache"));
    expect(
      within(screen.getByRole("region", { name: "Pull requests" })).getByText(
        "Every pull request merged.",
      ),
    ).toBeTruthy();
    await userEvent.click(within(table()).getByText("Sweep the README"));
    expect(
      within(screen.getByRole("region", { name: "Pull requests" })).getByText(
        "No pull request planned",
      ),
    ).toBeTruthy();
  });

  it("keeps an open ticket whose session is retired, with no word of its session", () => {
    renderPanel(withSession("Bob", { retired: "2027-01-15T08:00:05Z" }));
    expect(rowOf("Bust the asset cache").textContent).not.toContain("Bob");
  });

  it("keeps the table live beside a ticket's panel: another row swaps it, Escape closes it", async () => {
    renderPanel();
    await userEvent.click(within(table()).getByText("Fix the login redirect"));
    expect(screen.getByRole("region", { name: "Fix the login redirect" })).toBeTruthy();
    await userEvent.click(within(table()).getByText("Bust the asset cache"));
    expect(screen.queryByRole("region", { name: "Fix the login redirect" })).toBeNull();
    expect(screen.getByRole("region", { name: "Bust the asset cache" })).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Bust the asset cache" })).toBeNull(),
    );
    expect(table()).toBeTruthy();
  });

  it("opens a ticket's panel on a row click, with its status chip, the watcher's progress and summary", async () => {
    renderPanel();
    const link = screen.getByRole("link", { name: /Fix the login redirect/u });
    await userEvent.click(within(link).getByText("Fix the login redirect"));
    const panel = screen.getByRole("region", { name: "Fix the login redirect" });
    const state = panel.querySelector("[data-slot=ticket-state]")?.textContent ?? "";
    expect(state).toBe("Working");
    expect(within(panel).queryByText("Before")).toBeNull();
    expect(within(panel).queryByText("Confidence")).toBeNull();
    expect(within(panel).queryByText(/Watcher status/u)).toBeNull();
    expect(within(panel).getByText("42%")).toBeTruthy();
    expect(within(panel).getByRole("progressbar").getAttribute("aria-valuetext")).toBe(
      "42%, ±10 points, confidence 80%",
    );
    expect(panel.querySelector("[data-slot=ticket-summary]")?.textContent).toContain(
      "the fix is in the guard",
    );
    expect(within(panel).getByRole("link", { name: "Open chat with Ann" })).toBeTruthy();
    expect(panel.textContent).not.toContain("Ann");
  });

  it("draws the status, the meter and the summary in the one task cell, no Status or Progress column, a warning when stale", () => {
    renderPanel();
    const rows = within(table());
    expect(rows.queryByRole("columnheader", { name: /^Progress/u })).toBeNull();
    expect(rows.queryByRole("columnheader", { name: /^Status/u })).toBeNull();
    expect(rows.queryByRole("columnheader", { name: /^Summary/u })).toBeNull();
    const failing = rowOf("Bust the asset cache");
    const cell = rows.getByText("Bust the asset cache").closest("td");
    // The chip, the meter and the summary share the task's cell: nothing for a second column to overlap.
    expect(within(failing).getByText("70%").closest("td")).toBe(cell);
    expect(failing.querySelector("[data-slot=task-status]")?.closest("td")).toBe(cell);
    expect(
      within(failing).getByText("Cleared the stale keys", { exact: false }).closest("td"),
    ).toBe(cell);
    expect(within(failing).getAllByLabelText("Watcher behind or failing")).toHaveLength(1);
    // The chip and the meter sit on the state line, outside the row's link: no control inside the `<a>`.
    const link = failing.querySelector("a[data-primary]");
    expect(link?.querySelector("[data-slot=task-status], [data-slot=task-meter]")).toBeNull();
    expect(link?.textContent).toContain("Bust the asset cache");
  });

  it("still sorts by status and progress from View's Sort, though neither is a column", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const sort = (await screen.findByText("Sort")).closest("[role=group]");
    const orders = within(sort as HTMLElement)
      .getAllByRole("menuitemradio")
      .map((r) => r.textContent ?? "");
    expect(orders.some((o) => /^Status/u.test(o))).toBe(true);
    expect(orders.some((o) => /^Progress/u.test(o))).toBe(true);
  });

  it("leaves the meter off the state line while the experimental progress flag is off", () => {
    renderPanel(snapshotOf({ ...fixture, sections: { ...fixture.sections, progress: false } }));
    const rows = within(table());
    expect(rows.queryByRole("columnheader", { name: /^Progress/u })).toBeNull();
    // The flag covers the progress bar alone: the status chip, the summary under the title and the reason it waits on
    // all stay.
    expect(within(rowOf("Fix the login redirect")).getByText("Working")).toBeTruthy();
    const failing = rowOf("Bust the asset cache");
    expect(within(failing).getByText("Cleared the stale keys", { exact: false })).toBeTruthy();
    expect(failing.textContent).not.toContain("70%");
    // The watcher's behind-or-failing mark is not progress: it moves beside the status chip, exactly once.
    expect(within(failing).getAllByLabelText("Watcher behind or failing")).toHaveLength(1);
    expect(
      within(rowOf("Fix the login redirect")).queryByLabelText("Watcher behind or failing"),
    ).toBeNull();
  });

  it("draws a held ticket's last state dimmed, as of when and before what, beside what it waits on", async () => {
    // Task K's case: 98% on a ticket parked on a wait, and 51% on one queued behind its session's current one.
    const watcher = (progress: number) => ({
      error: null,
      held: true,
      last_ok: "2027-01-15T07:59:40Z",
      stale: false,
      state: {
        confidence: { reason: "The turns name the file.", value: 0.8 },
        progress,
        summary: "Opened PR #889; waits for #887 to merge.",
        updated_at: "2027-01-15T07:59:00Z",
      },
    });
    renderPanel(
      snapshotOf({
        ...fixture,
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.flatMap((s): Record<string, unknown>[] => {
            if (s.slug === "docs-sweep") {
              const waiting = {
                detail: "A card holds it for #887 to merge.",
                kind: "blocker",
                text: "Waiting on #887 to merge",
              };
              return [{ ...s, waiting, watcher: watcher(0.98) }];
            }
            if (s.slug === "cache-bust") {
              return [{ ...s, watcher: { ...s.watcher, state: null } }];
            }
            if (s.slug !== "fix-login") {
              return [s];
            }
            const behind = {
              ...s,
              created: "2027-01-15T08:00:05Z",
              id: "H",
              slug: "login-copy",
              title: "Reword the login page",
              waiting: {
                detail: "Ann runs fix-login first.",
                kind: "queued",
                text: "Queued behind F",
                ticket: "fix-login",
              },
              watcher: watcher(0.51),
            };
            return [s, behind];
          }),
        },
      }),
    );
    for (const [title, percent, chip] of [
      ["Reword the login page", "51%", "Queued"],
      ["Sweep the README", "98%", "Waiting"],
    ] as const) {
      const row = rowOf(title);
      expect(row.textContent).toContain(percent);
      expect(within(row).getByText(chip)).toBeTruthy();
      const summary = within(row).getByText("Opened PR #889; waits for #887 to merge.");
      expect(summary.className).toContain("italic");
      expect(within(row).getByText(/^as of /u)).toBeTruthy();
    }
    // The ticket its session is on reads its own, undimmed.
    const current = rowOf("Fix the login redirect");
    expect(current.textContent).toContain("42%");
    expect(within(current).getByText(/the fix is in the guard/u).className).not.toContain("italic");
    expect(within(current).queryByText(/^as of /u)).toBeNull();
    // The parked ticket's panel says the state is its last, and what stopped it.
    await userEvent.click(within(rowOf("Sweep the README")).getByText("Sweep the README"));
    const parked = screen.getByRole("region", { name: "Sweep the README" });
    expect(parked.textContent).toMatch(/Last state, as of .+, before it was held/u);
    expect(parked.querySelector("[data-slot=ticket-progress]")?.textContent).toMatch(/^98%/u);
    expect(parked.querySelector("[data-slot=ticket-summary]")?.textContent).toBe(
      "Opened PR #889; waits for #887 to merge.",
    );
    expect(within(parked).getByText("A card holds it for #887 to merge.")).toBeTruthy();
    // "No state yet." only where the watcher never wrote one.
    await userEvent.click(within(rowOf("Bust the asset cache")).getByText("Bust the asset cache"));
    const never = screen.getByRole("region", { name: "Bust the asset cache" });
    expect(never.querySelector("[data-slot=ticket-summary]")?.textContent).toBe("No state yet.");
    expect(never.textContent).not.toContain("Last state");
  });

  it("draws the status as a chip with, beside it, the card's close condition, in the row and the panel", async () => {
    const card = {
      clears: { kind: "merged", ref: "Les-Sherpas/overlord#306" },
      detail: null,
      id: "B57",
      kind: "wait",
      name: "wait-pr-merged",
      owner: null,
      probe: null,
      prose: "Waits on its pull request to merge.",
      raised: "2027-01-15T08:00:00Z",
      raised_by: "Bob",
      done_button: false,
      rule: null,
      rung: 0,
      session: "Bob",
      slug: "cache-bust",
      target: null,
      tone: "info",
    };
    renderPanel(
      withTickets({
        "cache-bust": {
          waiting: { card, detail: "A card holds it.", kind: "blocker", text: "wait-pr-merged" },
        },
      }),
    );
    const row = rowOf("Bust the asset cache");
    const chip = row.querySelector("[data-slot=task-status]");
    expect(chip?.getAttribute("data-status")).toBe("merge");
    expect(chip?.getAttribute("aria-label")).toBe("Waiting on merge");
    expect(chip?.textContent).toBe("Merge");
    const condition = row.querySelector("[data-slot=task-condition]");
    expect(condition?.textContent).toBe("Waits for PR #306 on overlord to merge");
    expect(chip?.closest("td")).toBe(condition?.closest("td"));
    expect(row.textContent).not.toContain("waiting");
    await userEvent.click(within(row).getByText("Bust the asset cache"));
    const panel = screen.getByRole("region", { name: "Bust the asset cache" });
    const state = panel.querySelector("[data-slot=ticket-state]")?.textContent ?? "";
    expect(state).toContain("Merge");
    expect(state).toContain("Waits for PR #306 on overlord to merge");
    expect(state).toContain("A card holds it.");
  });

  it("names a custom condition's script beside the chip, its description on hover", async () => {
    const probe = {
      broken: false,
      checks: 3,
      description: "the staging deploy of the PR reports green",
      name: "staging-green",
      next: null,
      script: "#!/bin/sh\nexit 1",
      args: {},
      reasons: null,
      review: "accepted",
      title: "the staging deploy is green",
    };
    renderPanel(
      withTickets({
        "cache-bust": {
          waiting: {
            card: {
              clears: { kind: "probe", ref: "staging-green" },
              detail: null,
              id: "B58",
              kind: "wait",
              name: "wait-staging-green",
              owner: null,
              probe,
              prose: "",
              raised: "2027-01-15T08:00:00Z",
              raised_by: "Bob",
              done_button: false,
              rule: null,
              rung: 0,
              session: "Bob",
              slug: "cache-bust",
              target: null,
              tone: "info",
            },
            detail: "A probe holds it.",
            kind: "blocker",
            text: "wait-staging-green",
          },
        },
      }),
    );
    const row = rowOf("Bust the asset cache");
    expect(row.querySelector("[data-slot=task-status]")?.textContent).toBe("Waiting");
    const condition = row.querySelector<HTMLElement>("[data-slot=task-condition]");
    expect(condition?.textContent).toBe("Waits until the staging deploy is green");
    if (condition === null) {
      throw new Error("no condition");
    }
    await userEvent.hover(condition);
    expect(await screen.findByText("the staging deploy of the PR reports green")).toBeTruthy();
  });

  it("keeps a ticket row's one control its panel", () => {
    renderPanel();
    const links = within(rowOf("Fix the login redirect")).getAllByRole("link");
    expect(links.filter((link) => link.tabIndex !== -1)).toHaveLength(1);
  });

  it("keeps the ID column off until the reader turns it on, then puts it first", () => {
    const names = () =>
      within(table())
        .getAllByRole("columnheader")
        .map((h) => h.textContent ?? "")
        .filter((name) => name !== "");
    renderPanel();
    expect(names()[0]).toMatch(/^Task/u);
    expect(names().some((name) => /^ID/u.test(name))).toBe(false);
    cleanup();
    window.localStorage.setItem("workspace.table.tasks.hidden", JSON.stringify(["progress", "pr"]));
    renderPanel();
    const kept = names();
    expect(kept[0]).toMatch(/^ID/u);
    expect(kept[1]).toMatch(/^Task/u);
    expect(kept.some((name) => /^Progress/u.test(name))).toBe(false);
    expect(kept.some((name) => /^PR/u.test(name))).toBe(false);
  });

  it("copies a ticket's id from its ID cell, says it copied, and does not open the ticket", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    showIds();
    renderPanel();
    const row = rowOf("Fix the login redirect");
    await user.click(within(row).getByRole("button", { name: "Copy id B" }));
    expect(writeText).toHaveBeenCalledWith("B");
    expect(await within(row).findByText("id B copied")).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Fix the login redirect" })).toBeNull();
    await user.click(within(row).getByText("Working"));
    expect(screen.getByRole("region", { name: "Fix the login redirect" })).toBeTruthy();
  });

  it("copies a ticket's id from the keyboard", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    showIds();
    renderPanel();
    within(rowOf("Sweep the README")).getByRole("button", { name: "Copy id C" }).focus();
    await user.keyboard("{Enter}");
    expect(writeText).toHaveBeenCalledWith("C");
  });

  it("says so when the clipboard refuses the id", async () => {
    const user = userEvent.setup();
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error("denied"));
    showIds();
    renderPanel();
    await user.click(
      within(rowOf("Fix the login redirect")).getByRole("button", { name: "Copy id B" }),
    );
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "error", title: "The id couldn't be copied" }),
    );
  });

  it("filters with the search box, which / focuses", async () => {
    renderPanel();
    await userEvent.keyboard("/");
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Search" }));
    await userEvent.keyboard("cache");
    expect(within(table()).getByText("Bust the asset cache")).toBeTruthy();
    expect(within(table()).queryByText("Fix the login redirect")).toBeNull();
  });

  it("filters by the session's activity, which has no column of its own", async () => {
    renderPanel(withStatus("Bob", { pane_gone: true }));
    expect(screen.queryByRole("button", { name: "Filter Activity" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    await userEvent.click(await screen.findByRole("menuitemcheckbox", { name: /Stopped/u }));
    await userEvent.keyboard("{Escape}");
    expect(within(table()).getByText("Bust the asset cache")).toBeTruthy();
    expect(within(table()).queryByText("Fix the login redirect")).toBeNull();
  });

  it("names a closed task's activity closed, and each status by its chip's words, in the filter, never none or a blank", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    const items = await screen.findAllByRole("menuitemcheckbox");
    expect(items.filter((i) => !/[a-z]/iu.test(i.textContent ?? ""))).toEqual([]);
    expect(items.some((i) => /^closed/iu.test(i.textContent ?? ""))).toBe(true);
    expect(items.some((i) => /^Waiting on merge/u.test(i.textContent ?? ""))).toBe(true);
  });

  it("filters by status, the chip's fixed set, from the toolbar: status has no column", async () => {
    renderPanel();
    expect(screen.queryByRole("button", { name: "Filter Status" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    await userEvent.click(
      await screen.findByRole("menuitemcheckbox", { name: /Waiting on merge/u }),
    );
    await userEvent.keyboard("{Escape}");
    expect(within(table()).getByText("Bust the asset cache")).toBeTruthy();
    expect(within(table()).queryByText("Fix the login redirect")).toBeNull();
  });

  it("with the one-key shortcuts off, the search names no / key", () => {
    setSingleKeys(false);
    try {
      renderPanel();
      const search = screen.getByRole("textbox", { name: "Search" });
      expect(search.getAttribute("aria-keyshortcuts")).toBeNull();
      expect(search.getAttribute("placeholder")).not.toMatch(/^\//u);
    } finally {
      setSingleKeys(true);
    }
  });

  it("draws the alerts in the home's warn band, open, each asking the main session for its remedy, and no provider incident", async () => {
    renderPanel(
      snapshotOf({
        ...fixture,
        host_alerts: [
          {
            expires: null,
            id: "host:memory-pressure:1",
            key: "memory-pressure",
            since: "2027-01-15T07:50:00Z",
            what: "builds paused",
            why: "memory at 82%: the oldest build keeps running",
          },
        ],
        status: {
          ...fixture.status,
          incidents: [
            {
              error: "429",
              model: "anthropic/claude-opus",
              profile: "worker",
              retries: 1,
              session: "Cy",
              since: null,
            },
          ],
          sessions: fixture.status.sessions.map((a) =>
            a.name === "Bob" ? { ...a, pane_gone: true } : a,
          ),
        },
      }),
    );
    const band = screen.getByRole("region", { name: "Alerts" });
    // At the desk every row shows; the fold control (hidden there) names what a phone folds.
    const toggle = within(band).getByRole("button", { name: "Show every alert" });
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(within(band).getByText("Bob stopped · builds paused")).toBeTruthy();
    // Cy's provider incident is its ticket's provider-incident card, never an alert.
    expect(within(band).queryByText(/Cy/u)).toBeNull();
    expect(within(band).getByText("clears when Bob runs again")).toBeTruthy();
    expect(
      within(band).getByText(
        /stopped: its session ended, so it takes no work and answers no messages/u,
      ),
    ).toBeTruthy();
    const restart = within(band).getByRole("button", { name: "Ask the lead to restart Bob…" });
    expect(restart.textContent).toBe("Restart Bob");
    await userEvent.click(restart);
    await userEvent.click(await screen.findByRole("button", { name: "Ask" }));
    await waitFor(() =>
      expect(calls).toContainEqual(
        expect.objectContaining({
          method: "POST",
          path: "/api/sessions/Lead/prompt",
          query: { project: PROJECT },
        }),
      ),
    );
    // Bob's session stopped: its ticket's dot reads Stopped.
    expect(
      within(rowOf("Bust the asset cache")).getByRole("img", { name: "Session: Stopped" }),
    ).toBeTruthy();
  });

  it("draws a host alert in the band with its own words and no remedy, and Dismiss clears its episode", async () => {
    const id = "host:memory-pressure:1796644800.000";
    renderPanel(
      snapshotOf({
        ...fixture,
        host_alerts: [
          {
            expires: "2027-01-15T08:05:00Z",
            id,
            key: "memory-pressure",
            since: "2026-12-07T12:00:00Z",
            what: "builds paused",
            why: "memory at 82%: the oldest build keeps running",
          },
        ],
      }),
    );
    const band = screen.getByRole("region", { name: "Alerts" });
    expect(within(band).getByText(/builds paused/u)).toBeTruthy();
    expect(within(band).queryByRole("button", { name: /^Ask the lead to/u })).toBeNull();
    await userEvent.click(
      within(band).getByRole("button", { name: "Dismiss until it recurs: builds paused" }),
    );
    await waitFor(() =>
      expect(calls).toContainEqual(
        expect.objectContaining({
          method: "POST",
          path: `/api/alerts/${encodeURIComponent(id)}/dismiss`,
          query: { project: PROJECT },
        }),
      ),
    );
  });

  it("answers a worker's leftover ask from its ticket's menu, though the page lists only the main session's", async () => {
    const before = getReaderRequest()?.seq ?? 0;
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for fix-login" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Open Ann's ask" }));
    expect(getReaderRequest()?.seq).toBeGreaterThan(before);
    expect(getReaderRequest()).toMatchObject({ item: "ask:1", tab: "questions" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("marks a working ticket whose session asks the owner, counts it, and opens that ask from its chip, naming the task", async () => {
    const before = getReaderRequest()?.seq ?? 0;
    renderPanel();
    const pulse = screen.getByRole("region", { name: "Task pulse" });
    expect(within(pulse).getByText("asking you").closest("li")?.textContent).toBe("1asking you");
    const chip = within(rowOf("Fix the login redirect")).getByRole("button", {
      name: /^Asks you/u,
    });
    expect(
      within(rowOf("Sweep the README")).queryByRole("button", { name: /^Asks you/u }),
    ).toBeNull();
    await userEvent.click(chip);
    expect(getReaderRequest()?.seq).toBeGreaterThan(before);
    expect(getReaderRequest()).toMatchObject({ item: "ask:1", tab: "questions" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("keeps three direct verbs in the ticket menu and the main session's in one submenu", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for fix-login" }));
    const menu = await screen.findByRole("menu");
    expect(
      within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual([
      "Open Ann's ask",
      "Open a terminal here",
      "Steer Ann directly",
      "Take off Ann…",
      "Ask the lead to…",
      "Delete now…",
    ]);
  });

  it("offers no session's verbs on a ticket no session holds", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for docs-sweep" }));
    const menu = await screen.findByRole("menu");
    expect(
      within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Open a terminal here", "Ask the lead to…", "Delete now…"]);
  });

  it("keeps a row's menu open through a poll that brings a new snapshot", async () => {
    const { rerender } = renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for fix-login" }));
    const menu = await screen.findByRole("menu");
    rerender(snapshotOf(structuredClone(fixture)));
    expect(screen.getByRole("menu")).toBe(menu);
    expect(within(menu).getByRole("menuitem", { name: "Take off Ann…" })).toBeTruthy();
  });

  it("takes a ticket off its session after a confirm, and a refusal names the action and the ticket", async () => {
    renderPanel();
    const takeOff = async () => {
      await userEvent.click(screen.getByRole("button", { name: "Actions for fix-login" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "Take off Ann…" }));
      await userEvent.click(await screen.findByRole("button", { name: "Take it off Ann" }));
    };
    await takeOff();
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "success", title: "took fix-login off Ann" }),
    );
    expect(calls.map((c) => c.path)).toContain("/api/tickets/fix-login/deallocate");
    refusal = "not yours";
    await takeOff();
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "not yours",
        kind: "error",
        title: "Couldn't take fix-login off Ann",
      }),
    );
  });

  it("warns that a held ticket's session is released, then deletes it in one go", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for fix-login" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete now…" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).getByText("Ann is working on it: it will be stopped and released."),
    ).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "success", title: "deleted fix-login" }),
    );
    expect(calls.map((c) => c.path)).toContain("/api/tickets/fix-login/delete");
  });

  it("keeps the plain warning for a ticket no session holds", async () => {
    renderPanel();
    await userEvent.click(screen.getByRole("button", { name: "Actions for docs-sweep" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Delete now…" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Its row and history go; this cannot be undone.")).toBeTruthy();
    expect(within(dialog).queryByText(/working on it/iu)).toBeNull();
  });

  it("heads itself in the workspace's word for tasks, the toolbar inside its header", () => {
    renderPanel();
    const header = screen.getByRole("heading", { level: 1, name: "Tasks" }).closest("header");
    if (header === null) {
      throw new Error("the heading sits in no header");
    }
    expect(within(header).getByRole("textbox", { name: "Search" })).toBeTruthy();
  });

  it("leaves the subscription's usage to the shell's bar, and the machinery to its own pages", () => {
    renderPanel();
    expect(screen.queryByRole("region", { name: "Subscription usage" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Roles & jobs" })).toBeNull();
    expect(screen.queryByRole("region", { name: "Schedules" })).toBeNull();
  });
});

/** The fixture with `patch` applied to the ticket `slug`, and `extra` tickets after the fixture's. */
function withTickets(
  patch: Record<string, Record<string, unknown>>,
  extra: Record<string, unknown>[] = [],
): Snapshot {
  const subjects = fixture.table.subjects.map((s) => ({ ...s, ...patch[s.slug] }));
  return snapshotOf({
    ...fixture,
    table: { ...fixture.table, subjects: [...subjects, ...extra] },
  });
}

describe("what a ticket waits on", () => {
  /** The status chip of the row titled `title`: its key and its words in full. */
  const chipOf = (title: string) => {
    const chip = rowOf(title).querySelector("[data-slot=task-status]");
    return [chip?.getAttribute("data-status"), chip?.getAttribute("aria-label")];
  };

  it("reads it from overlordd's fact on every ticket nobody works, and Working on one in a turn", () => {
    renderPanel();
    expect(chipOf("Bust the asset cache")).toEqual(["merge", "Waiting on merge"]);
    expect(chipOf("Sweep the README")).toEqual(["not-started", "Not started"]);
    expect(chipOf("Fix the login redirect")).toEqual(["working", "Working"]);
  });

  it("reads idle in the warning colour when overlordd says nothing explains it, or sends no fact", () => {
    renderPanel(
      withTickets({
        "cache-bust": { waiting: undefined },
        "docs-sweep": {
          waiting: { detail: "Nothing holds it.", kind: "unknown", text: "Waiting on: unknown" },
        },
      }),
    );
    for (const title of ["Bust the asset cache", "Sweep the README"]) {
      expect(chipOf(title)).toEqual(["idle", "Idle"]);
      expect(rowOf(title).querySelector("[data-slot=task-status]")?.getAttribute("data-tone")).toBe(
        "warn",
      );
    }
  });

  it("links the ticket a queued or dependent one waits behind to its panel", async () => {
    const behind = (slug: string, waiting: Record<string, unknown>) => ({
      ...fixture.table.subjects[2],
      created: "2027-01-15T08:00:09Z",
      id: slug,
      slug,
      title: `Ticket ${slug}`,
      waiting,
      watcher: undefined,
    });
    renderPanel(
      withTickets({}, [
        behind("row-wrap", {
          detail: "Bob runs D first: this one starts once it closes.",
          kind: "queued",
          text: "Queued behind D · Bust the asset cache",
          ticket: "cache-bust",
        }),
        behind("row-dep", {
          detail: "Needs the migration first.",
          kind: "dep",
          text: "Waits on cache-bust",
          ticket: "cache-bust",
        }),
      ]),
    );
    expect(chipOf("Ticket row-dep")).toEqual(["task", "Waiting on task"]);
    expect(chipOf("Ticket row-wrap")).toEqual(["not-started", "Not started"]);
    const dep = rowOf("Ticket row-dep");
    await userEvent.click(
      within(dep).getByRole("link", { name: /task “Bust the asset cache” to close/u }),
    );
    expect(screen.getByRole("region", { name: "Bust the asset cache" })).toBeTruthy();
  });

  it("finds a ticket by its status words", async () => {
    renderPanel();
    await userEvent.type(screen.getByRole("textbox", { name: "Search" }), "prepar");
    expect(within(table()).getByText("Bust the asset cache")).toBeTruthy();
    expect(within(table()).queryByText("Sweep the README")).toBeNull();
  });
});

describe("a list page's view in the URL", () => {
  it("reads a filter value left with a stray % as written, rather than failing the page", () => {
    expect(readView({ f: "state:%" }, TICKETS_VIEW).filters).toEqual({ state: ["%"] });
  });

  it("keeps a filter on the empty value through the URL, and a real ~ apart from it", () => {
    const view = { ...TICKETS_VIEW, filters: { model: ["", "~"] } };
    const search = writeView(view, TICKETS_VIEW);
    expect(search.f).toBe("model:~,%7E");
    expect(readView(search, TICKETS_VIEW).filters).toEqual({ model: ["", "~"] });
  });

  it("round-trips search, filters, sort and grouping, leaving the defaults out", () => {
    const view = {
      filters: { source: ["slack", "gmail work"] },
      group: null,
      q: "cir",
      sort: [
        { desc: true, id: "age" },
        { desc: false, id: "level" },
      ],
    };
    const search = writeView(view, TICKETS_VIEW);
    expect(search).toEqual({
      f: "source:slack,gmail%20work",
      group: "none",
      q: "cir",
      sort: "-age,level",
    });
    expect(readView(search, TICKETS_VIEW)).toEqual(view);
    expect(writeView(TICKETS_VIEW, TICKETS_VIEW)).toEqual({
      f: undefined,
      group: undefined,
      q: undefined,
      sort: undefined,
    });
  });

  it("opens a link from before a Show toggle became a filter with no filter, its own filters kept", () => {
    expect(fromToggle({ closed: 1, project: "/p", q: "x" }, "closed")).toEqual({
      f: "",
      project: "/p",
      q: "x",
    });
    expect(fromToggle({ closed: 1, f: "status:paused" }, "closed")).toEqual({
      f: "status:paused",
    });
    expect(fromToggle({ f: "status:paused" }, "closed")).toEqual({ f: "status:paused" });
  });
});

/** The fixture with the waiting fact of `cache-bust` (Bob, between turns) of `kind`. */
function waitingKind(kind: string): Snapshot {
  return withTickets({ "cache-bust": { waiting: { detail: "d", kind, text: kind } } });
}

describe("the Tasks page under a live update", () => {
  it("marks a row whose status changed in its new chip's tone, and never on the first draw", () => {
    const { rerender } = renderPanel(waitingKind("ci_running"));
    expect(table().querySelectorAll("[data-changed]")).toHaveLength(0);
    rerender(waitingKind("merge_call"));
    const row = rowOf("Bust the asset cache");
    expect(row.getAttribute("data-changed")).toBe("outline");
    expect(within(row).getByLabelText("Waiting on merge")).toBeTruthy();
    expect(table().querySelectorAll("[data-changed]")).toHaveLength(1);
    rerender(waitingKind("ci_failing"));
    expect(rowOf("Bust the asset cache").getAttribute("data-changed")).toBe("destructive");
  });
});

/** A node that answers, as overlordd reports it on a node session (`HomeView.node`). */
const LAPTOP = {
  load_at: "2027-01-15T08:00:08Z",
  load_average: 0.42,
  name: "laptop-work",
  online: true,
  parked: null,
  parked_since: null,
};

describe("a node session on the Tasks page", () => {
  it("wears its node's badge beside its task's title; a task run on this machine wears none", () => {
    renderPanel(withStatus("Ann", { node: LAPTOP }));
    const badge = within(rowOf("Fix the login redirect"))
      .getByText("laptop-work")
      .closest("[data-slot=node-badge]");
    expect(badge?.getAttribute("data-state")).toBe("online");
    expect(badge?.textContent).toBe("Runs on node laptop-work");
    expect(rowOf("Bust the asset cache").querySelector("[data-slot=node-badge]")).toBeNull();
  });

  it("reads node asleep once its node went silent and parked it, in neutral text", () => {
    renderPanel(
      withStatus("Ann", {
        node: { ...LAPTOP, online: false, parked: "silent", parked_since: "2027-01-15T08:00:10Z" },
      }),
    );
    const badge = rowOf("Fix the login redirect").querySelector("[data-slot=node-badge]");
    expect(badge?.getAttribute("data-state")).toBe("asleep");
    expect(within(badge as HTMLElement).getByText("node asleep")).toBeTruthy();
    expect(badge?.outerHTML).not.toMatch(/text-(warn|destructive|danger)/u);
  });
});
