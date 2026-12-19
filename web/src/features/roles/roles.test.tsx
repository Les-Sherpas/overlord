import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { PanelLink } from "@overlord/core/panel/context";
import { clockTime } from "@overlord/core/time";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { ROLES_VIEW, RolesPage } from "./RolesPage";

const PROJECT = "/test/workspace";
/** The clock the route hands the page: 2027-01-15T08:00:30Z, the age step it reads at. */
const NOW = 1_800_000_030_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);
const TITLE = "Roles & jobs";

/** A panel link as the router would write it: a session's chat, or the tasks' table with a ticket's panel open. */
function hrefOf(link: PanelLink): string {
  if (link.to === "/sessions/$name") {
    return `/sessions/${link.params.name}`;
  }
  return link.to === "/tasks" ? `/tasks?task=${link.search.task}` : "#";
}

/** The page with its view held in state, as the route holds it in the URL. */
function Harness({
  snapshot,
  open,
}: {
  readonly snapshot: Snapshot;
  readonly open: (link: PanelLink) => void;
}) {
  const [view, setView] = useState(ROLES_VIEW);
  return (
    <RolesPage
      hrefOf={hrefOf}
      now={NOW}
      onView={setView}
      open={open}
      project={PROJECT}
      snapshot={snapshot}
      view={view}
    />
  );
}

function renderRoles(snapshot: Snapshot = SNAPSHOT, open: (link: PanelLink) => void = vi.fn()) {
  window.localStorage.clear();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness open={open} snapshot={snapshot} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

const SLACK = {
  source: "slack",
  next_scan: "2027-01-15T08:20:30Z",
  run: { at: "2027-01-15T07:50:30Z", detail: null, phase: "done" },
  scan_start_ts: "2027-01-15T07:49:30Z",
  scan_end_ts: "2027-01-15T07:50:30Z",
};
const GMAIL = {
  source: "gmail-work",
  next_scan: null,
  run: { at: "2027-01-15T07:55:30Z", detail: "gmail token expired", phase: "error" },
  scan_start_ts: null,
  scan_end_ts: null,
};
/** The fixture's workers alone: its reviewer Rex is a standing role, which the page lists. */
const others = fixture.status.sessions.filter((s) => s.profile === "worker");

const ORLA = {
  agent: "overlord",
  bound: true,
  home: "Orla",
  instance: null,
  last_activity: "2027-01-15T07:58:30Z",
  model: "anthropic/claude-opus-5-5",
  name: "Orla",
  pane: "Orla",
  pane_gone: false,
  profile: "orchestrator",
  status: "working",
};
const REX = fixture.status.sessions.find((s) => s.profile === "reviewer");

/** A merge slot `n` into `o/r#main`, owned by Ann; `over` sets what a case reads. */
function slot(n: number, state: string, over: object = {}) {
  return {
    age_seconds: 0,
    areas: [],
    base: "main",
    carried_by: null,
    carries: [],
    checks: { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] },
    default_base: "main",
    depends: [],
    eta_minutes: null,
    expires: null,
    head: `t${n}`,
    hold: null,
    landed: null,
    off_default: false,
    position: null,
    pr: n + 100,
    repo: "o/r",
    review: "",
    session: "Ann",
    size: "medium",
    slot: n,
    slug: `t${n}`,
    state,
    train: null,
    train_state: null,
    waiting: "",
    ...over,
  };
}

/** The fixture with `status`'s fields and the cron rows replaced. */
function withMachinery(status: object, crons: readonly object[] | null): Snapshot {
  return snapshotOf({ ...fixture, crons, status: { ...fixture.status, ...status } });
}

function cron(over: object) {
  return {
    action: "scout.scan",
    args: {},
    created: "2027-01-15T08:00:00Z",
    enabled: true,
    last_run: null,
    last_status: null,
    next_run: null,
    updated: "2027-01-15T08:00:00Z",
    ...over,
  };
}

const MACHINERY = withMachinery(
  {
    jobs: {
      "nightly-digest": {
        cron: "digest",
        last_end: null,
        run: { at: "2027-01-15T08:00:00Z", detail: null, phase: "running" },
      },
      sweep: {
        cron: "sweep",
        last_end: null,
        run: { at: "2027-01-15T07:55:30Z", detail: "", phase: "error" },
      },
    },
    scouts: [SLACK, GMAIL],
    sessions: others,
  },
  [cron({ name: "digest", next_run: "2027-01-15T09:00:30Z", schedule: "0 9 * * *" })],
);

function table(): HTMLElement {
  return screen.getByRole("table", { name: TITLE });
}

/** A row of the table, by the text that names it. */
function row(name: string): HTMLElement {
  const found = within(table()).getByText(name).closest("tr");
  if (found === null) {
    throw new Error(`${name} has no row`);
  }
  return found;
}

/** A scout's row: every one is named by the `scout` word, so it is found by its source. */
function sourceRow(source: string): HTMLElement {
  const found = within(table())
    .getAllByRole("row")
    .find((tr) => tr.textContent?.includes(source));
  if (found === undefined) {
    throw new Error(`${source} has no row`);
  }
  return found;
}

describe("the Roles & jobs page", () => {
  it("lists each source switched on from status.scouts, then each job with its run, its reason when it failed, and what comes next", () => {
    renderRoles(MACHINERY);
    const slack = sourceRow("slack");
    expect(slack.textContent).toContain("done 10m ago");
    expect(slack.textContent).toContain("in 20m");
    // Its last run failed with a reason.
    const gmail = sourceRow("gmail-work");
    expect(gmail.textContent).toContain("error 5m ago");
    expect(within(gmail).getByText("gmail token expired").className).toContain("text-destructive");
    // A job's next firing is its cron row's; one whose cron row is gone has none.
    const digest = row("Nightly-digest");
    expect(digest.textContent).toContain("running 30s ago");
    expect(digest.textContent).toContain("in 1h");
    const sweep = row("Sweep");
    expect(sweep.textContent).toContain("error 5m ago");
    expect(sweep.textContent).not.toMatch(/in \d/u);
  });

  it("on a phone, says what each value on a row's second line is, and leaves a running run to say itself", () => {
    vi.stubGlobal("innerWidth", 390);
    renderRoles(MACHINERY);
    const slack = sourceRow("slack");
    expect(slack.textContent).toContain("watches slack");
    expect(slack.textContent).toContain("last run done 10m ago");
    expect(slack.textContent).toContain("next in 20m");
    const digest = row("Nightly-digest");
    expect(digest.textContent).toContain("running 30s ago");
    expect(digest.textContent).not.toContain("last run running");
  });

  it("offers in View's Sort only the orders a reader sorts the page by: name, last run and next", async () => {
    vi.stubGlobal("innerWidth", 390);
    renderRoles(MACHINERY);
    await userEvent.click(screen.getByRole("button", { name: "View" }));
    const sort = (await screen.findByText("Sort")).closest("[role=group]");
    const orders = within(sort as HTMLElement)
      .getAllByRole("menuitemradio")
      .map((r) => r.textContent?.split(" ")[0]);
    expect(orders).toEqual(["Default", "Name", "Name", "Last", "Last", "Next", "Next"]);
  });

  it("groups the rows by kind, each group folding on its header", async () => {
    renderRoles(MACHINERY);
    const rows = within(table());
    expect(rows.getByRole("button", { name: /^Scout\s*2$/u })).toBeTruthy();
    expect(rows.queryByRole("button", { name: /^Triager/u })).toBeNull();
    expect(rows.getByRole("button", { name: /^Job\s*2$/u })).toBeTruthy();
    await userEvent.click(rows.getByRole("button", { name: /^Job\s*2$/u }));
    expect(rows.queryByText("Sweep")).toBeNull();
  });

  it("says so when the workspace has no standing roles", () => {
    renderRoles(
      snapshotOf({
        ...fixture,
        status: {
          ...fixture.status,
          jobs: null,
          scouts: [],
          sessions: others,
          watchers: { ...fixture.status.watchers, enabled: false },
        },
        table: {
          ...fixture.table,
          subjects: fixture.table.subjects.map(({ watcher: _, ...t }) => t),
        },
      }),
    );
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("No roles & jobs yet")).toBeTruthy();
  });

  it("says it is off, not that it has none, while the roles section is off", () => {
    renderRoles(snapshotOf({ ...fixture, sections: { ...fixture.sections, roles: false } }));
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.getByText("Roles & jobs are off")).toBeTruthy();
  });

  it("lists the orchestrator first, linked to its chat, with its live state, model, last activity and what it counts in the merge queue", () => {
    renderRoles(
      withMachinery(
        {
          merge_slots: [
            slot(7, "ready", { position: 2 }),
            slot(8, "called", { expires: "2027-01-15T08:20:30Z", position: 1 }),
            slot(9, "expired", { expires: "2027-01-15T07:50:30Z" }),
          ],
          scouts: [SLACK],
          sessions: [...others, ORLA, REX],
        },
        null,
      ),
    );
    const groups = within(table())
      .getAllByRole("button", { name: /^(Orchestrator|Reviewer|Scout)\s*\d$/u })
      .map((b) => b.textContent?.replace(/\d/u, ""));
    expect(groups).toEqual(["Orchestrator", "Reviewer", "Scout"]);
    const orla = row("Orla");
    expect(within(orla).getByRole("link", { name: /Orla/u }).getAttribute("href")).toBe(
      "/sessions/Orla",
    );
    expect(within(orla).getByTitle("Working")).toBeTruthy();
    expect(orla.textContent).toContain("anthropic/claude-opus-5-5");
    expect(orla.textContent).not.toContain("workspace");
    expect(orla.textContent).toContain("active 2m ago");
    expect(orla.textContent).toContain("1 merge slot waiting, 1 called, 1 expired");
  });

  it("draws the merge queue as a board: a base's slots in calling order with their number, pull request, owner, turn and deadline, a slot not yet attached too", () => {
    renderRoles(
      withMachinery(
        {
          merge_slots: [
            slot(455, "ordered", { eta_minutes: 20, pr: null, waiting: "its pull request" }),
            slot(453, "ready", { position: 2, session: "Bob" }),
            slot(452, "called", { expires: "2027-01-15T08:20:30Z", position: 1 }),
            slot(454, "preparing", { eta_minutes: 5, position: null, waiting: "its gate" }),
          ],
          sessions: [...others, ORLA, REX],
        },
        null,
      ),
    );
    const queue = screen.getByRole("region", { name: "Merge slots on o/r#main" });
    const lines = within(queue)
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    // A turn is said as one: on a phone no column title stands above it.
    expect(lines).toEqual([
      "#452o/r#552 · Ann · t452calledturn nowdue in 20m",
      "#453o/r#553 · Bob · t453readyturn 2nd",
      "#454o/r#554 · Ann · t454its gatepreparing—ETA 5m",
      "#455no PR yet · Ann · t455its pull requestordered—ETA 20m",
    ]);
  });

  it("says what auto-merge is above the queue, with the line that tells what the move from lanes changed, and flags a base that is not the default branch", () => {
    renderRoles(
      withMachinery(
        {
          auto_merge: "ask",
          auto_merge_change:
            "The merge lanes were replaced by one option: auto-merge is now `ask` (a lane was on).",
          merge_slots: [slot(7, "ready", { base: "release", off_default: true, position: 1 })],
          sessions: [...others, ORLA, REX],
        },
        null,
      ),
    );
    const board = screen.getByRole("region", { name: "Merge queue" });
    expect(within(board).getByText(/^Auto-merge is ask:/u)).toBeTruthy();
    expect(within(board).getByText(/^The merge lanes were replaced by one option/u)).toBeTruthy();
    expect(
      within(screen.getByRole("region", { name: "Merge slots on o/r#release" })).getByText(
        "Base release, not main",
      ),
    ).toBeTruthy();
  });

  it("lists a train declared before its pull request exists, its carried pull requests under it, and flags one whose driver is gone", () => {
    const carried = (n: number, extra: object) => ({
      ...slot(n, "ready", { pr: 200 + n }),
      carried_by: null,
      train: 3,
      train_state: "assembling",
      ...extra,
    });
    renderRoles(
      withMachinery(
        {
          merge_slots: [
            carried(10, {}),
            carried(11, { landed: { at: null, sha: "17d5599abc", train: 322 }, state: "merged" }),
            slot(12, "ready"),
          ],
          merge_trains: [
            {
              base: "main",
              carries: [10, 11],
              created: "2027-01-15T07:00:00Z",
              driver: "Ann",
              id: 3,
              note: null,
              pr: null,
              repo: "o/r",
              slot: null,
              stale: true,
              state: "assembling",
              waiting:
                "its driver Ann is gone: `merge train end --id 3` gives what it carries back to the queue",
            },
          ],
          scouts: [SLACK],
          sessions: [...others, ORLA, REX],
        },
        null,
      ),
    );
    const orla = row("Orla");
    expect(orla.textContent).toContain("1 merge slot waiting, 1 train assembling");
    expect(orla.textContent).toContain("o/r#main train (assembling) · Ann · driver gone");
    expect(orla.textContent).toContain("merge train end --id 3");
    // Each carried slot reads which train it rides, or that it landed, never a bare `ready`.
    expect(orla.textContent).toContain("#10 · PR #210 in merge train (assembling)");
    expect(orla.textContent).toContain("#11 · PR #211 landed in #322 as 17d5599");
    // A slot riding no train keeps its own row on the board.
    expect(
      within(screen.getByRole("region", { name: "Merge slots on o/r#main" })).getAllByRole(
        "listitem",
      ),
    ).toHaveLength(1);
  });

  it("says an orchestrator with no live slot is idle, a model it does not set is the workspace's, and a reviewer whose session is gone is stopped", () => {
    renderRoles(
      snapshotOf({
        ...fixture,
        status: {
          ...fixture.status,
          merge_slots: [],
          sessions: [...others, { ...ORLA, model: null }, REX],
        },
        table: {
          ...fixture.table,
          workspace: { ...fixture.table.workspace, model: "openai/gpt-6" },
        },
      }),
    );
    const orla = row("Orla");
    expect(orla.textContent).toContain("idle, no merge slots");
    expect(orla.textContent).toContain("openai/gpt-6 · workspace");
    const rex = row("Rex");
    expect(within(rex).getByTitle("Stopped")).toBeTruthy();
    expect(rex.textContent).toContain("idle, no review");
    expect(within(rex).getByRole("link", { name: /Rex/u }).getAttribute("href")).toBe(
      "/sessions/Rex",
    );
  });

  it.each([
    { doing: "reviewing o/r#12", name: "reviewing a request", state: "reviewing" },
    {
      doing: "reviewing o/r#12 for 7 min",
      heldMinutes: 7,
      name: "reviewing for a while",
      state: "reviewing",
    },
    {
      doing: "idle, no review",
      name: "reviewing with no request named",
      reviewing: "",
      state: "reviewing",
    },
    {
      doing: "idle, no review",
      name: "reviewing with a null request",
      reviewing: null,
      state: "reviewing",
    },
    { doing: "idle, no review", name: "idle holding a stale request", state: "idle" },
    {
      doing: "idle, no review",
      heldMinutes: null,
      name: "idle with held minutes null, as status prints an idle reviewer",
      reviewing: null,
      state: "idle",
    },
  ])("says a reviewer $name: its doing reads$doing", ({ doing, reviewing, state, heldMinutes }) => {
    renderRoles(
      snapshotOf({
        ...fixture,
        status: {
          ...fixture.status,
          sessions: [
            {
              ...REX,
              pane_gone: false,
              reviewing: reviewing === undefined ? "o/r#12" : reviewing,
              state,
              held_minutes: heldMinutes ?? null,
            },
          ],
        },
      }),
    );
    expect(row("Rex").textContent).toContain(doing);
  });

  it("lists the watchers: their model, a summary, and a line per open ticket with its state, last success and error verbatim", () => {
    renderRoles();
    const watchers = row("Watchers");
    expect(watchers.textContent).toContain("mimic/claude-sonnet-5-5:low");
    expect(watchers.textContent).toContain("2 watchers: 1 failing, 1 ok");
    // Worst first: the failing one, its error in error's colour, then the healthy one; each whole line is its link.
    const links = within(watchers).getAllByRole("link");
    expect(links.map((a) => a.textContent)).toEqual([
      "Bust the asset cache · failing · last ok 20m ago",
      "Fix the login redirect · ok · last ok 50s ago",
    ]);
    expect(
      within(watchers).getByText("the model run failed (exit 2): 429 overloaded").className,
    ).toContain("text-destructive");
    expect(watchers.className).toContain("bg-destructive-soft");
  });

  /** The fixture with every open ticket's watcher replaced by `watcher`. */
  function withWatchers(watcher: object): Snapshot {
    const subjects = fixture.table.subjects.map((t) =>
      t.closed === null && t.watcher !== undefined ? { ...t, watcher } : t,
    );
    return snapshotOf({ ...fixture, table: { ...fixture.table, subjects } });
  }

  it("opens a watcher's ticket from its line", async () => {
    const open = vi.fn();
    renderRoles(SNAPSHOT, open);
    const link = within(row("Watchers")).getByRole("link", { name: /^Bust the asset cache/u });
    expect(link.getAttribute("href")).toBe("/tasks?task=cache-bust");
    await userEvent.click(link);
    expect(open).toHaveBeenCalledWith({
      search: { project: PROJECT, task: "cache-bust" },
      to: "/tasks",
    });
  });

  it("says at a glance since when every watcher fails, each line with its error verbatim", () => {
    const error = "Mimic POST /v1/messages answered 500 api_error: internal error";
    renderRoles(
      withWatchers({
        error,
        held: false,
        last_ok: "2027-01-15T07:08:00Z",
        stale: true,
        state: null,
      }),
    );
    const watchers = row("Watchers");
    expect(watchers.textContent).toContain(
      `2 watchers, all failing since ${clockTime(Date.parse("2027-01-15T07:08:00Z"))}`,
    );
    expect(within(watchers).getAllByText(error)).toHaveLength(2);
  });

  it("says a healthy set is all ok, with no error and no alarm on the row", () => {
    renderRoles(
      withWatchers({
        error: null,
        held: false,
        last_ok: "2027-01-15T07:59:40Z",
        stale: false,
        state: null,
      }),
    );
    const watchers = row("Watchers");
    expect(watchers.textContent).toContain("2 watchers, all ok");
    expect(watchers.querySelector(".text-destructive")).toBeNull();
    expect(watchers.className).not.toContain("bg-destructive-soft");
  });
});
