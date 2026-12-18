import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { SUMMARY_SPLIT_KEY } from "@overlord/core/sessions/summarySplit";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect, useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

/** The fixture's own clock, so every "ago" is stable. */
const NOW = 1_800_000_020_000;
const SNAPSHOT: Snapshot = snapshotOf(fixture);

/** The page with its view and open ticket held in state, as the route holds them in the URL. */
function Page({
  snapshot,
  initial,
}: {
  readonly snapshot: Snapshot;
  /** The ticket whose panel opens first, by slug. */
  readonly initial?: string;
}) {
  const [view, setView] = useState(TICKETS_VIEW);
  const [shown, setShown] = useState<string | null>(initial ?? null);
  return (
    <TicketsPage
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
      now={NOW}
      readAt={NOW}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      show={setShown}
      shown={shown}
      snapshot={snapshot}
      view={view}
    />
  );
}

/** What the live story fires to append an entry: the page bumps `fix-login`'s `history_head`, as a snapshot does. */
const LIVE_APPEND = new EventTarget();

/** `fix-login`'s history after the live entry landed. */
const LIVE_HISTORY = {
  entries: [
    {
      at: "2027-01-15T08:00:20Z",
      by: "Ann",
      id: 200,
      kind: "note",
      text: "Pushed the guard fix; `just test` is green on the head.",
      tier: "milestone",
    },
  ],
  head: 200,
  next_before: null,
};

/** The page whose `fix-login` history head moves when `LIVE_APPEND` fires, as a snapshot carrying the new head does. */
function LivePage() {
  const [head, setHead] = useState<number | undefined>(undefined);
  useEffect(() => {
    const bump = () => setHead(LIVE_HISTORY.head);
    LIVE_APPEND.addEventListener("append", bump);
    return () => LIVE_APPEND.removeEventListener("append", bump);
  }, []);
  const subjects = fixture.table.subjects.map((s) =>
    s.slug === "fix-login" && head !== undefined ? { ...s, history_head: head } : s,
  );
  return (
    <Page
      initial="fix-login"
      snapshot={snapshotOf({ ...fixture, table: { ...fixture.table, subjects } })}
    />
  );
}

/** `fix-login`'s history, the shape `GET /api/tickets/{slug}/history` answers: newest first, milestones and summmary
 * revisions with the patch that made them. */
const HISTORY = {
  entries: [
    {
      at: "2027-01-15T08:00:05Z",
      data: {
        patch: {
          add: [
            "Reproduced the bounce on a fresh session; the guard runs before the cookie is parsed.",
          ],
          del: ["Read the router and the session cookie path."],
        },
        progress: [0.42, 0.68],
        status: "implementing",
      },
      id: 9,
      kind: "summary",
      text: "Reproduced the bounce on a fresh session; the guard runs before the cookie is parsed.",
      tier: "milestone",
    },
    {
      at: "2027-01-15T08:00:04Z",
      by: "Ann",
      detail:
        "Moved the check after the cookie is parsed, and wrote a test for the redirect loop. Next: the CI run, then the merge ticket.",
      id: 8,
      kind: "note",
      text: "Guard moved after the cookie parse; a test now pins the loop.",
      tier: "milestone",
    },
    {
      at: "2027-01-15T07:59:30Z",
      data: { on: "the main session", kind: "main", target: "" },
      id: 7,
      kind: "unblocked",
      text: "No longer waiting on the main session: Lead answered.",
      tier: "routine",
    },
    {
      at: "2027-01-15T07:58:02Z",
      data: { on: "the main session", kind: "main", target: "" },
      id: 6,
      kind: "blocked",
      text: "Waiting on the main session.",
      tier: "milestone",
    },
    {
      at: "2027-01-15T07:57:40Z",
      data: { pr: 889, repo: "acme/app" },
      id: 5,
      kind: "pr_opened",
      text: "acme/app #889 opened.",
      tier: "milestone",
    },
    {
      at: "2027-01-14T16:20:00Z",
      data: { pr: 889, repo: "acme/app" },
      id: 4,
      kind: "merge_ticket",
      text: "Merge requested for acme/app #889.",
      tier: "routine",
    },
    {
      at: "2027-01-14T16:18:00Z",
      data: { pr: 887, repo: "acme/app" },
      id: 3,
      kind: "pr_merged",
      text: "acme/app #887 merged.",
      tier: "milestone",
    },
    {
      at: "2027-01-13T09:12:00Z",
      by: "Ann",
      id: 2,
      kind: "note",
      text: "Route and handler read; the bounce only shows on a fresh session.",
      tier: "milestone",
    },
    {
      at: "2027-01-13T09:00:00Z",
      id: 1,
      kind: "created",
      text: "Task created.",
      tier: "milestone",
    },
  ],
  head: 9,
  next_before: null,
};

/** The long history: four days, so the list scrolls back to its first entry. */
const LONG_HISTORY = {
  ...HISTORY,
  entries: [
    ...HISTORY.entries,
    ...Array.from({ length: 18 }, (_, i) => ({
      at: `2027-01-${String(12 - Math.floor(i / 6)).padStart(2, "0")}T${String(20 - (i % 6)).padStart(2, "0")}:10:00Z`,
      by: "Ann",
      id: 100 + i,
      kind: i % 3 === 0 ? "summary" : "note",
      text:
        i % 3 === 0
          ? `Summary revision ${i + 1}: the guard test is written, the CI run still pending.`
          : `Milestone ${i + 1}: read another part of the auth path and wrote the case down.`,
      tier: i % 4 === 0 ? "routine" : "milestone",
    })),
  ],
  head: 140,
};

const meta = {
  args: { snapshot: SNAPSHOT },
  component: Page,
  decorators: [withDockFrame, withPage, withDock],
  parameters: {
    api: {
      // The dock's Brief reads the same snapshot as the page.
      "GET /api/snapshot": SNAPSHOT,
      "GET /api/tickets/cache-bust/history": { entries: [], head: null, next_before: null },
      "GET /api/tickets/docs-sweep/history": { entries: [], head: null, next_before: null },
      "GET /api/tickets/fix-login/history": HISTORY,
    },
    layout: "fullscreen",
  },
  title: "Features/Sessions/TicketsPage",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The tasks, one flat table: the open ones first, what needs the eye first, then the closed ones, folded. */
export const Default: Story = {};

/** The closed tasks' group unfolded. */
export const ClosedShown: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: /^Closed tasks/u }));
    await expect(canvas.getByText("Tidy the log rotation")).toBeTruthy();
  },
};

/** A watcher's last state on a ticket no session is on: held, so nothing updates it. */
function held(progress: number) {
  return {
    error: null,
    held: true,
    last_ok: "2027-01-15T07:59:40Z",
    stale: false,
    state: {
      confidence: { reason: "The turns name the pull request.", value: 0.8 },
      progress,
      summary: "Opened PR #889; waits for #887 to merge.",
      updated_at: "2027-01-15T07:59:00Z",
    },
  };
}

const HELD_SNAPSHOT: Snapshot = snapshotOf({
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
        return [{ ...s, waiting, watcher: held(0.95) }];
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
        watcher: held(0.51),
      };
      return [s, behind];
    }),
  },
});

/**
 * A ticket on `session` in the table and in the host's `status`, in the host's word (null: it has not answered), with
 * the waiting fact the server writes for it: the host's `waiting` when given, else its unknown one, naming its session.
 */
function onHost(
  slug: string,
  title: string,
  session: string,
  host: { word: string | null; gone?: boolean; waiting?: Record<string, unknown> },
) {
  const waiting = host.waiting ?? {
    detail: `Overlord can see no reason it waits: no task ahead of it, no question for you, nothing ${session} said it waits for, no checks running and no merge in line. Ask ${session} where it stands.`,
    kind: "unknown",
    text: "Waiting on: unknown",
  };
  const base = fixture.table.subjects[0];
  return {
    session: {
      ...fixture.status.sessions[0],
      name: session,
      pane_gone: host.gone === true,
      status: host.word,
    },
    subject: {
      ...base,
      created: "2027-01-15T08:00:07Z",
      id: slug,
      session,
      slug,
      title,
      waiting,
      watcher: undefined,
    },
  };
}

const HOSTED = [
  onHost("asks", "Ask the user which tone", "Dee", {
    waiting: {
      detail: "Dee asked you something: answer its ask.",
      kind: "ask",
      text: "Waiting on your answer",
    },
    word: "blocked",
  }),
  onHost("starts", "Start the migration", "Eve", { word: null }),
  onHost("gone", "Repair the lost session", "Fay", { gone: true, word: null }),
  onHost("retries", "Retry the provider call", "Gus", { word: "working" }),
];

/** Dee's pending ask, so its row and panel show the chip the owner answers it from. */
const DEE_ASK = {
  call: null,
  created: "2027-01-15T08:00:12Z",
  html: '<form><p>Which tone for the release notes?</p><label><input type="radio" name="tone" value="warm" checked> Warm</label><label><input type="radio" name="tone" value="plain"> Plain</label></form>',
  id: 2,
  session: "Dee",
};

const ACTIVITY_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  asks: [...fixture.asks, DEE_ASK],
  status: {
    ...fixture.status,
    incidents: [
      {
        error: "429 rate limited",
        model: null,
        profile: "worker",
        retries: 1,
        session: "Gus",
        since: null,
      },
    ],
    sessions: [...fixture.status.sessions, ...HOSTED.map((h) => h.session)],
  },
  table: {
    ...fixture.table,
    subjects: [...fixture.table.subjects, ...HOSTED.map((h) => h.subject)],
  },
});

/**
 * Every session activity as the dot before the title: working (green, pulsing), asking (blue), a provider incident
 * (amber), stopped (red), starting (dashed ring), idle (grey), and no session (hollow ring); the closed task has none.
 */
export const EveryActivity: Story = { args: { snapshot: ACTIVITY_SNAPSHOT } };

/**
 * Open tickets nobody is on: one parked on a wait, one queued behind the current one of whoever runs it. Each keeps its
 * last progress and summary, dimmed and marked "as of …", beside its status chip.
 */
export const HeldTicketsKeepTheirLastState: Story = {
  args: { snapshot: HELD_SNAPSHOT },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    for (const [title, percent] of [
      ["Reword the login page", "51%"],
      ["Sweep the README", "95%"],
    ] as const) {
      const row = canvas.getByText(title).closest("tr");
      await expect(row?.textContent).toContain(percent);
      await expect(row?.textContent).toContain("as of");
    }
  },
};

/** A parked ticket's panel: its last state, as of when and before it parked, under what it waits on. */
export const ParkedTicketPanel: Story = {
  args: { initial: "docs-sweep", snapshot: HELD_SNAPSHOT },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("region", { name: "Sweep the README" });
    await expect(panel.textContent).toMatch(/before it parked/u);
  },
};

/** The same page in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** The same page on a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

const NO_CHECKS = { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] };

/** Epoch seconds a few minutes before the story opens, so a running check's time reads as it would live. */
const NOW_S = Math.floor(Date.now() / 1000);

/**
 * `checks` with one run per check it counts: `pass` passed, `pending` running (the last `queued` of them not started),
 * each failed one; running ones started 4m ago and usually take 9m.
 */
function withRuns(checks: {
  readonly pass: number;
  readonly pending: number;
  readonly fail: readonly {
    readonly name: string;
    readonly step: string | null;
    readonly url: string;
    readonly log: string | null;
  }[];
  readonly queued?: number;
}) {
  const queued = checks.queued ?? 0;
  const runs = [
    ...Array.from({ length: checks.pass }, (_, i) => ({
      finished: NOW_S - 120,
      name: `check-${i + 1}`,
      started: NOW_S - 400,
      state: "passed",
      usual: null,
    })),
    ...checks.fail.map((f) => ({
      finished: NOW_S - 60,
      name: f.name,
      started: NOW_S - 300,
      state: "failed",
      usual: null,
    })),
    ...Array.from({ length: checks.pending }, (_, i) => {
      const waits = i >= checks.pending - queued;
      return {
        finished: null,
        name: `job-${i + 1}`,
        started: waits ? null : NOW_S - 250 + i * 30,
        state: waits ? "queued" : "running",
        usual: 540,
      };
    }),
  ];
  return { ...NO_CHECKS, ...checks, runs };
}

/** A link of `repo` (owner/name), open with no slot unless `over` says otherwise. */
function taskLink(link: number, repo: string, over: Record<string, unknown> = {}) {
  const pr = over.pr === undefined ? 1000 + link : (over.pr as number | null);
  return {
    base: "main",
    branch: `feat/item-${link}`,
    checks: NO_CHECKS,
    link,
    merge_sha: null,
    pr,
    repo,
    self_review: null,
    slot: null,
    slot_state: null,
    state: "open",
    url: pr === null ? null : `https://github.com/${repo}/pull/${pr}`,
    ...over,
  };
}

/**
 * The PR column's links, one ticket each: a pending branch with its slot ordered, two repositories at once (one CI
 * failed, one running), an open pull request whose checks passed over its called slot, a merged one, and none planned.
 */
const LINKS_BY_SLUG: Readonly<Record<string, unknown[]>> = {
  "cache-bust": [
    taskLink(21, "les-sherpas/overlord", {
      pr: null,
      slot: 86,
      slot_state: "ordered",
      state: "pending",
    }),
  ],
  "docs-sweep": [
    taskLink(22, "les-sherpas/overlord", {
      checks: withRuns({
        fail: [
          {
            log: null,
            name: "lint",
            step: "biome",
            url: "https://ci.example/9",
          },
        ],
        pass: 8,
        pending: 0,
      }),
      pr: 1080,
      slot: 87,
      slot_state: "preparing",
    }),
    taskLink(23, "acme/web", {
      checks: withRuns({ fail: [], pass: 4, pending: 3, queued: 1 }),
      pr: 412,
    }),
  ],
  "fix-login": [
    taskLink(24, "les-sherpas/overlord", {
      checks: { ...withRuns({ fail: [], pass: 12, pending: 0 }), ignored: 2 },
      pr: 1077,
      self_review: {
        findings: 2,
        session: "Ann",
        sha: "6df827ff3a1c9d0b2e4f5a6b7c8d9e0f1a2b3c4d",
        summary: "Two findings, both fixed.",
        tool: "omp-review",
        ts: 1_768_464_000,
      },
      slot: 88,
      slot_state: "called",
    }),
  ],
  "tidy-logs": [
    taskLink(25, "les-sherpas/overlord", {
      checks: withRuns({ fail: [], pass: 14, pending: 0 }),
      pr: 1076,
      state: "merged",
    }),
  ],
};

/** A ticket with no pull request planned, drawn beside the four the fixture has. */
const NO_PR = {
  ...(fixture.table.subjects.find((s) => s.slug === "docs-sweep") as object),
  all_merged: false,
  closed: null,
  id: "H",
  links: [],
  session: null,
  slug: "no-pr-yet",
  title: "Decide whether to open a PR",
  watcher: undefined,
};

const LINKS_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  table: {
    ...fixture.table,
    subjects: [
      ...fixture.table.subjects.map((s) => ({
        ...s,
        all_merged: s.slug === "tidy-logs",
        links: LINKS_BY_SLUG[s.slug] ?? [],
      })),
      NO_PR,
    ],
  },
});

/** Every kind of link in the PR column, one ticket each, two repositories on one. */
export const EveryPrState: Story = {
  args: { snapshot: LINKS_SNAPSHOT },
};

/** Every kind of link in the PR column, in the dark. */
export const EveryPrStateDark: Story = {
  args: { snapshot: LINKS_SNAPSHOT },
  globals: { theme: "dark" },
};

const BASE_SUBJECT = fixture.table.subjects.find(
  (s) => s.slug === "cache-bust",
) as (typeof fixture.table.subjects)[number];

/** A row of the Status column story: `progress` and `summary` the watcher's state, `waiting` overlordd's fact, `links` its PRs. */
function statusRow(
  id: string,
  slug: string,
  title: string,
  over: {
    readonly session?: string | null;
    readonly waiting?: Record<string, unknown> | null;
    readonly links?: unknown[];
    readonly progress?: number;
    readonly summary?: string;
  },
) {
  const state =
    over.progress === undefined || BASE_SUBJECT.watcher?.state == null
      ? null
      : {
          ...BASE_SUBJECT.watcher.state,
          progress: over.progress,
          summary: over.summary ?? BASE_SUBJECT.watcher.state.summary,
        };
  const { waiting: _, ...rest } = BASE_SUBJECT;
  return {
    ...rest,
    id,
    links: over.links ?? [],
    session: over.session === undefined ? "Bob" : over.session,
    slug,
    title,
    ...(over.waiting == null ? {} : { waiting: over.waiting }),
    watcher: {
      ...BASE_SUBJECT.watcher,
      error: null,
      last_ok: "2027-01-15T08:00:10Z",
      stale: false,
      state,
    },
  };
}

/** A waiting fact held by a Blockers card of `kind`, ending on `clears`. */
function cardWait(
  kind: string,
  clears: { readonly kind: string; readonly ref: string | null },
  extra: Record<string, unknown> = {},
) {
  return {
    card: {
      clears,
      detail: null,
      id: "B57",
      kind,
      name: kind === "wait" ? "wait-pr-merged" : kind,
      owner: null,
      probe: null,
      prose: "",
      raised: "2027-01-15T08:00:00Z",
      raised_by: "Bob",
      done_button: false,
      rule: null,
      rung: 0,
      session: "Bob",
      slug: "x",
      target: null,
      tone: "info",
      ...extra,
    },
    detail: "A Blockers card holds it.",
    kind: "blocker",
    text: kind,
  };
}

/**
 * The Status column's every kind of row: ready for its merge call, CI running 3/6, CI failed, working, idle between turns,
 * one nobody holds yet, and the card waits (a merge, a custom probe, the guard, a park), an ask and a dependency.
 */
const STATUS_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  asks: [],
  table: {
    ...fixture.table,
    sessions: fixture.table.sessions.map((s) =>
      s.name === "Ann" ? { ...s, open_subjects: "research-cache" } : s,
    ),
    subjects: [
      statusRow("R1", "ready-117", "Guard the merge slot on a force push", {
        links: [
          taskLink(31, "les-sherpas/overlord", {
            checks: withRuns({ fail: [], pass: 6, pending: 0 }),
            pr: 117,
            slot: 117,
            slot_state: "ready",
          }),
        ],
        progress: 0.85,
        summary: "Pushed the guard; the gate is green on the head.",
        waiting: {
          detail: "#117 is ready and waits for the orchestrator to call it.",
          kind: "merge_call",
          text: "Ready to call · #117",
        },
      }),
      statusRow("R2", "ci-118", "Retry the webhook on a 502", {
        links: [
          taskLink(32, "les-sherpas/overlord", {
            checks: withRuns({ fail: [], pass: 3, pending: 3, queued: 1 }),
            pr: 118,
            slot: 118,
            slot_state: "preparing",
          }),
        ],
        progress: 0.75,
        summary: "Backoff in place; the slot is called and CI runs.",
        waiting: {
          detail: "#118's checks run on its head.",
          kind: "ci_running",
          text: "CI running · #118",
        },
      }),
      statusRow("R3", "ci-119", "Cap the transcript at 10k lines", {
        links: [
          taskLink(33, "les-sherpas/overlord", {
            checks: withRuns({
              fail: [{ log: null, name: "lint", step: "biome", url: "https://ci.example/9" }],
              pass: 5,
              pending: 0,
            }),
            pr: 119,
            slot: 119,
            slot_state: "preparing",
          }),
        ],
        progress: 0.7,
        summary: "Capped the buffer; lint fails on an unused import.",
        waiting: {
          detail: "#119's lint check failed: biome.",
          kind: "ci_failing",
          text: "CI failing · #119 · lint",
        },
      }),
      statusRow("R4", "research-cache", "Find why the asset cache misses", {
        progress: 0.2,
        session: "Ann",
        summary: "Reading the cache keys and the CDN logs.",
      }),
      statusRow("R5", "idle-docs", "Document the node approval flow", {
        progress: 0.4,
        session: "Cy",
        summary: "Drafted the section; ended its turn.",
        waiting: {
          detail:
            "Cy finished its turn and holds the ticket; nothing runs and nothing it said it waits for.",
          kind: "unknown",
          text: "Waiting on: unknown",
        },
      }),
      statusRow("R6", "queued-pr", "Rename the merge train verbs", {
        session: null,
        waiting: {
          detail: "Nobody holds it yet: it waits to be handed to a session.",
          kind: "unassigned",
          text: "Not given to a session yet",
        },
      }),
      statusRow("R7", "merge-306", "Relay the Mac's Chrome to node sessions", {
        progress: 0.9,
        summary: "Ready and approved; the slot waits for its call.",
        waiting: cardWait("wait", { kind: "merged", ref: "Les-Sherpas/overlord#306" }),
      }),
      statusRow("R8", "staging-probe", "Ship the invoice export to staging", {
        progress: 0.8,
        summary: "Deployed; waits for staging to report green.",
        waiting: cardWait(
          "wait",
          { kind: "probe", ref: "staging-green" },
          {
            probe: {
              broken: false,
              checks: 4,
              description: "The staging deploy of the export reports green on /health.",
              name: "staging-green",
              next: null,
              script: "#!/bin/sh\ncurl -fsS https://staging.example/health",
              args: {},
              reasons: null,
              review: "accepted",
              title: "the staging deploy is green",
            },
          },
        ),
      }),
      statusRow("R9", "guard-push", "Push the hotfix to main", {
        progress: 0.6,
        summary: "The guard refused a push to main.",
        waiting: cardWait("rule", { kind: "moved-on", ref: "Bob" }, { tone: "warn" }),
      }),
      statusRow("R10", "parked-dpa", "Turn on the EU data residency", {
        progress: 0.5,
        summary: "Code ready behind a flag; parked until the DPA is signed.",
        waiting: cardWait(
          "parked",
          { kind: "hand", ref: "user" },
          { owner: "user", prose: "the DPA with the host is signed" },
        ),
      }),
      statusRow("R11", "ask-copy", "Reword the onboarding email", {
        progress: 0.3,
        summary: "Drafted two versions; asked which one to send.",
        waiting: {
          detail: "Bob asked you something: answer its ask.",
          kind: "ask",
          text: "Waiting on your answer",
        },
      }),
      statusRow("R12", "dep-api", "Call the new billing API", {
        progress: 0.4,
        summary: "Client written; waits on the API task.",
        waiting: {
          detail: "Needs the billing API live first.",
          kind: "dep",
          text: "Waits on review-117",
          ticket: "review-117",
        },
      }),
    ],
  },
});

/** The Status column's every kind of row, light. */
export const StatusColumn: Story = { args: { snapshot: STATUS_SNAPSHOT } };

/** The Status column's every kind of row, dark. */
export const StatusColumnDark: Story = {
  args: { snapshot: STATUS_SNAPSHOT },
  globals: { theme: "dark" },
};

/** The Status column's every kind of row on a phone. */
export const StatusColumnOnAPhone: Story = {
  args: { snapshot: STATUS_SNAPSHOT },
  globals: { viewport: { value: "mobile1" } },
};

/** A ticket's pull requests in its panel: two repositories, one with a failed check and its step. */
export const TicketPanelPullRequests: Story = {
  args: { initial: "docs-sweep", snapshot: LINKS_SNAPSHOT },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("region", { name: "Pull requests" });
    await expect(within(panel).getByRole("link", { name: /^overlord #1080/u })).toBeTruthy();
    await expect(within(panel).getByText("biome")).toBeTruthy();
  },
};

/** A closed ticket whose every pull request merged: the panel says so. */
export const TicketPanelAllMerged: Story = {
  args: { initial: "tidy-logs", snapshot: LINKS_SNAPSHOT },
};

/** A watcher summary far longer than its cell. */
const LONG_SUMMARY =
  "Read the router, reproduced the bounce on a fresh session, traced it to the guard that runs before the session " +
  "cookie is parsed, moved the check after it, and wrote a test for the redirect loop; the CI run is still pending.";

const LONG_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s) =>
      s.slug === "fix-login" && s.watcher?.state != null
        ? { ...s, watcher: { ...s.watcher, state: { ...s.watcher.state, summary: LONG_SUMMARY } } }
        : s,
    ),
  },
});

/** A long summary wraps to two lines and ends in an ellipsis; its "ago" leads its first line, inside the cell. */
async function summaryClamped(canvasElement: HTMLElement): Promise<void> {
  const summary = within(canvasElement).getByTitle(LONG_SUMMARY);
  const line = Number.parseFloat(getComputedStyle(summary).lineHeight);
  await expect(summary.clientHeight).toBeGreaterThan(line * 1.5);
  await expect(summary.clientHeight).toBeLessThanOrEqual(line * 2 + 1);
  await expect(summary.scrollHeight).toBeGreaterThan(summary.clientHeight);
  const stamp = summary.firstElementChild;
  await expect(stamp?.textContent).toMatch(/ago · $/u);
  const cell = summary.closest("td")?.getBoundingClientRect();
  const at = stamp?.getBoundingClientRect();
  await expect(
    at !== undefined && cell !== undefined && at.width > 0 && at.right <= cell.right,
  ).toBe(true);
}

/** A long watcher summary, two lines at most. */
export const LongSummary: Story = {
  args: { snapshot: LONG_SNAPSHOT },
  play: ({ canvasElement }) => summaryClamped(canvasElement),
};

/** The long summary on a phone. */
export const LongSummaryOnAPhone: Story = {
  args: { snapshot: LONG_SNAPSHOT },
  globals: { viewport: { value: "mobile1" } },
  play: ({ canvasElement }) => summaryClamped(canvasElement),
};

const LONG_TITLE =
  "Stop repeated macOS file/permission prompts when the daemon restarts, and make a readable ligatured font the default";

const LONG_TITLE_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s) =>
      s.slug === "fix-login" ? { ...s, title: LONG_TITLE } : s,
    ),
  },
});

/** A title longer than its cell wraps in full; only the summary under it is cut. */
async function titleWrapped(canvasElement: HTMLElement): Promise<void> {
  const title = within(canvasElement).getByText(LONG_TITLE);
  await expect(title.scrollHeight).toBeLessThanOrEqual(title.clientHeight + 1);
  await expect(getComputedStyle(title).textOverflow).not.toBe("ellipsis");
  const cell = title.closest("td")?.getBoundingClientRect();
  await expect(cell !== undefined && title.getBoundingClientRect().right <= cell.right).toBe(true);
}

/** A long title wraps in full. */
export const LongTitle: Story = {
  args: { snapshot: LONG_TITLE_SNAPSHOT },
  play: ({ canvasElement }) => titleWrapped(canvasElement),
};

/** The long title on a phone. */
export const LongTitleOnAPhone: Story = {
  args: { snapshot: LONG_TITLE_SNAPSHOT },
  globals: { viewport: { value: "mobile1" } },
  play: ({ canvasElement }) => titleWrapped(canvasElement),
};

/**
 * A ticket's panel open beside the table: its watcher's progress, statuses, confidence and summary. Docked on the
 * table's right from its top, never stacked under the list.
 */
export const TicketPanelOpen: Story = {
  args: { initial: "fix-login" },
  parameters: {
    api: {
      "GET /api/artifacts": [
        {
          createdTs: 1_800_000_000,
          endedTs: null,
          file: "/w/.lavish/login/index.html",
          id: "art-k3j9x2qd",
          session: "Ann",
          slug: "fix-login",
          state: "open",
          title: "Login redirect options",
          updatedTs: 1_800_000_000,
        },
      ],
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const panel = (
      await canvas.findByRole("complementary", { name: "Side panel" })
    ).getBoundingClientRect();
    const table = canvas.getByRole("table", { name: "Tasks" }).getBoundingClientRect();
    await expect(panel.left).toBeGreaterThanOrEqual(table.right - 1);
    await expect(panel.top).toBeLessThan(table.top);
  },
};

/** The fixture with `fix-login`'s watcher state patched, its panel open. */
function panelWith(state: Record<string, unknown> | null): Story {
  const subjects = fixture.table.subjects.map((s) =>
    s.slug === "fix-login" && s.watcher !== undefined
      ? {
          ...s,
          watcher: {
            ...s.watcher,
            state: state === null ? null : { ...s.watcher.state, ...state },
          },
        }
      : s,
  );
  return {
    args: {
      initial: "fix-login",
      snapshot: snapshotOf({ ...fixture, table: { ...fixture.table, subjects } }),
    },
  };
}

/** A dense one-paragraph note, as sessions wrote them: paragraphs and wrapping, no syntax shown in the row. */
export const TicketPanelDenseNote: Story = panelWith({
  summary:
    "Cutover prep done earlier; C1 PRs handled (#157 merged, #593 rebased/force-pushed). #593's merge call was briefly re-called then revoked, and the orchestrator clarified the base moved.",
});

/** A structured note: headline, bullets, code, a link and a hash with no break point. */
export const TicketPanelStructuredNote: Story = panelWith({
  summary:
    "## Woodpecker cutover prepared\n\n- **State**: #157 merged, #593 rebased and force-pushed.\n- **Verified**: `just check` green on `4f9c2d1a7b3e`; [PR #593](https://github.com/Les-Sherpas/overlord/pull/593).\n- **Blocked** on the orchestrator: merge call revoked.\n\n1. Wait for the call.\n2. Rebase, gate, merge.\n\n```sh\njust web-gate\n```\n\nhttps://example.com/a/very/long/url/with/no/break/points/at/all/0123456789abcdef0123456789abcdef0123456789abcdef",
});

/** An empty note leaves no gap. */
export const TicketPanelEmptyNote: Story = panelWith({ summary: "" });

/** High confidence: a narrow band around the progress. */
export const TicketPanelHighConfidence: Story = panelWith({
  confidence: { reason: "The turns name the file and the failing test.", value: 0.95 },
  progress: 0.6,
});

/** Low confidence: a wide band; the info icon opens from the keyboard with its reason. */
export const TicketPanelLowConfidence: Story = {
  ...panelWith({
    confidence: { reason: "The turns say little about what is left.", value: 0.25 },
    progress: 0.5,
  }),
  play: async ({ canvasElement }) => {
    const icon = within(canvasElement).getByRole("button", { name: "Why this confidence" });
    icon.focus();
    await userEvent.keyboard("{Enter}");
    await expect(
      await within(document.body).findByText(/say little about what is left/u),
    ).toBeTruthy();
  },
};

/** The watcher's last error, as a danger card; the ticket whose watcher failed. */
export const TicketPanelWithError: Story = {
  args: { initial: "cache-bust" },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    await expect((await within(panel).findByRole("alert")).textContent).toContain("429 overloaded");
  },
};

/** A ticket whose watcher never wrote a state because every call fails: its panel says so, with the last failure. */
export const WatcherFailingBeforeAnyState: Story = {
  args: {
    initial: "fix-login",
    snapshot: snapshotOf({
      ...fixture,
      table: {
        ...fixture.table,
        subjects: fixture.table.subjects.map((s) =>
          s.slug === "fix-login"
            ? {
                ...s,
                watcher: {
                  ...s.watcher,
                  error: "Mimic at http://127.0.0.1:8080 answered 500 api_error: internal error",
                  last_ok: null,
                  state: null,
                },
              }
            : s,
        ),
      },
    }),
  },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("region", {
      name: "Fix the login redirect",
    });
    await expect((await within(panel).findByRole("alert")).textContent).toContain("api_error");
  },
};

/** A ticket's history in its panel: milestones and summary revisions newest first, a patch one click away. */
export const TicketPanelHistory: Story = {
  args: { initial: "fix-login" },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    const list = await within(panel).findByRole("region", { name: /History/u });
    await expect(within(list).getByText("acme/app #889")).toBeTruthy();
    await userEvent.click(within(list).getByRole("button", { name: /What changed/u }));
    await expect(within(list).getByText(/^removed:/u)).toBeTruthy();
  },
};

/** A long history, scrolled to the reader's first entry. */
export const TicketPanelHistoryStart: Story = {
  args: { initial: "fix-login" },
  parameters: {
    api: { "GET /api/tickets/fix-login/history": LONG_HISTORY },
  },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    const list = await within(panel).findByRole("region", { name: /History/u });
    await userEvent.click(within(panel).getByRole("button", { name: /Jump to start/u }), {
      pointerEventsCheck: 0,
    });
    await expect(await within(list).findByText(/^Start of the story/u)).toBeTruthy();
  },
};

/** The fixture the live story's read answers from; its play appends to it, as overlordd would. */
const LIVE_FIXTURE = { ...LONG_HISTORY, entries: [...LONG_HISTORY.entries] };

/** A reader scrolled down while an entry arrives: they keep their place and read the "new entry" pill. */
export const TicketPanelHistoryLiveEntry: Story = {
  args: { initial: "fix-login" },
  parameters: {
    api: { "GET /api/tickets/fix-login/history": LIVE_FIXTURE },
  },
  render: () => <LivePage />,
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    const list = await within(panel).findByRole("region", { name: /History/u });
    await within(list).findByText(/^Milestone 5/u);
    list.scrollTop = 300;
    list.dispatchEvent(new Event("scroll"));
    LIVE_FIXTURE.entries.unshift(...LIVE_HISTORY.entries);
    LIVE_APPEND.dispatchEvent(new Event("append"));
    await expect(await within(panel).findByRole("button", { name: /new entr/u })).toBeTruthy();
  },
};

/** The history in the dark. */
export const TicketPanelHistoryDark: Story = {
  args: { initial: "fix-login" },
  globals: { theme: "dark" },
};

/** The history docked at its narrowest: the time column moves into the meta line. */
export const TicketPanelHistoryNarrow: Story = {
  args: { initial: "fix-login" },
  globals: { viewport: { value: "mobile1" } },
};

/** `fix-login` with the long summary and its pull request: more facts than the summary's 45% holds. */
const SPLIT_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s) =>
      s.slug === "fix-login" && s.watcher?.state != null
        ? {
            ...s,
            links: LINKS_BY_SLUG[s.slug] ?? [],
            watcher: { ...s.watcher, state: { ...s.watcher.state, summary: LONG_SUMMARY } },
          }
        : s,
    ),
  },
});

/** The split stories open on the summary's own height: no height a story before chose. */
const splitStory = {
  args: { initial: "fix-login", snapshot: SPLIT_SNAPSHOT },
  beforeEach: () => window.localStorage.removeItem(SUMMARY_SPLIT_KEY),
  parameters: { api: { "GET /api/tickets/fix-login/history": LONG_HISTORY } },
} satisfies Story;

/**
 * The summary on the card, the history on the sidebar surface below a full rule, the handle on that rule. The summary
 * fits its content up to 45% of the panel and fades at the bottom where it is cut.
 */
export const TicketPanelSplit: Story = {
  ...splitStory,
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    const handle = await within(panel).findByRole("separator", { name: "Resize the summary" });
    await expect(within(panel).getByTestId("summary-fade")).toBeVisible();
    await expect(handle.getAttribute("aria-valuenow")).toBe("45");
  },
};

/** The split in the dark. */
export const TicketPanelSplitDark: Story = { ...splitStory, globals: { theme: "dark" } };

/** The handle from the keyboard: ↓ grows the summary a step, Home and End take it to either end, kept for a reload. */
export const TicketPanelSplitKeys: Story = {
  ...splitStory,
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("complementary", { name: "Side panel" });
    const handle = await within(panel).findByRole("separator", { name: "Resize the summary" });
    const px = () => Number.parseInt(handle.getAttribute("aria-valuetext") ?? "", 10);
    handle.focus();
    const before = px();
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    await expect(px()).toBe(before + 32);
    await userEvent.keyboard("{Home}");
    await expect(px()).toBe(96);
    await userEvent.keyboard("{End}");
    await expect(handle.getAttribute("aria-valuenow")).toBe(handle.getAttribute("aria-valuemax"));
    await expect(window.localStorage.getItem(SUMMARY_SPLIT_KEY)).toBe(
      JSON.stringify({ summary: px() }),
    );
  },
};

/** On a phone: one scroller, no handle; the History band sticks to the top once scrolled to. */
export const TicketPanelSplitOnAPhone: Story = {
  ...splitStory,
  globals: { viewport: { value: "mobile1" } },
  play: async ({ canvasElement }) => {
    const body = within(canvasElement.ownerDocument.body);
    const list = await body.findByRole("region", { name: /History/u });
    await within(list).findByText(/^Milestone 5/u);
    await expect(body.queryByRole("separator", { name: "Resize the summary" })).toBeNull();
    const scroller = list.closest("[data-slot=ticket-scroller]") as HTMLElement;
    const band = scroller.querySelector("[data-slot=history-band]") as HTMLElement;
    scroller.scrollTop = scroller.scrollHeight / 2;
    await expect(
      Math.abs(band.getBoundingClientRect().top - scroller.getBoundingClientRect().top),
    ).toBeLessThan(1);
  },
};

/** The panel docked at its narrowest: the header zone wraps. */
export const TicketPanelNarrow: Story = {
  ...panelWith({}),
  globals: { viewport: { value: "mobile1" } },
};

/** The panel on a phone, in the dock's sheet. */
export const TicketPanelOpenOnAPhone: Story = {
  args: { initial: "fix-login" },
  globals: { viewport: { value: "mobile1" } },
};

/** The panel docked narrow with the experimental progress flag off: no progress bar, nothing left in its place. */
export const TicketPanelProgressOff: Story = {
  args: {
    initial: "fix-login",
    snapshot: snapshotOf({ ...fixture, sections: { ...fixture.sections, progress: false } }),
  },
  globals: { viewport: { value: "mobile1" } },
};

/** A workspace with no ticket. */
export const Empty: Story = {
  args: {
    snapshot: snapshotOf({
      ...fixture,
      sections: { ...fixture.sections, roles: false },
      table: {
        ...fixture.table,
        sessions: [],
        subjects: [],
        workspace: { ...fixture.table.workspace, main: "" },
      },
    }),
  },
};

/** Ann's task runs on a node that answers; Bob's on one gone silent, its session parked (decision D15). */
const NODE_SNAPSHOT: Snapshot = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((s) => {
      if (s.name === "Ann") {
        const node = {
          load_at: "2027-01-15T08:00:08Z",
          load_average: 0.42,
          name: "laptop-work",
          online: true,
          parked: null,
          parked_since: null,
        };
        return { ...s, node };
      }
      if (s.name === "Bob") {
        const node = {
          load_at: "2027-01-15T07:52:40Z",
          load_average: 1.87,
          name: "server-eu",
          online: false,
          parked: "silent",
          parked_since: "2027-01-15T07:53:30Z",
        };
        return { ...s, node };
      }
      return s;
    }),
  },
});

/** Node sessions: each wears its node's badge beside its task's title, a parked one `node asleep`; the open panel says
 * where its session runs and its node's last load. */
export const NodeSessions: Story = {
  args: { initial: "cache-bust", snapshot: NODE_SNAPSHOT },
  play: async ({ canvasElement }) => {
    const panel = await within(canvasElement).findByRole("region", {
      name: "Bust the asset cache",
    });
    await expect(panel.textContent).toMatch(/node asleep, parked/u);
  },
};

/** The same in the dark. */
export const NodeSessionsDark: Story = { ...NodeSessions, globals: { theme: "dark" } };

/** The same on a phone. */
export const NodeSessionsOnAPhone: Story = {
  ...NodeSessions,
  globals: { viewport: { value: "mobile1" } },
};
