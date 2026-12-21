import type { Snapshot } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn, within } from "storybook/test";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { taskLink, withRuns } from "./fixtures";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

/*
 * The Tasks row's one state-first cell (`TaskCell`) as the real table draws it: its state line (ask, status chip, why it
 * waits, meter), the title, the summary, then its checks line, with the PR and age beside it. The shapes a row takes on
 * the live page: one task alone, twelve at once, a long repository name, a merge slot, no pull request, a slot blocked
 * behind others, a task waiting on another, a session asking the owner. Synthetic data.
 */

/** The fixture's own clock, so every "ago" is stable. */
const NOW = 1_800_000_020_000;

const BASE = fixture.table.subjects.find(
  (s) => s.slug === "cache-bust",
) as (typeof fixture.table.subjects)[number];

/** A task row: `progress` and `summary` the watcher's state, `waiting` overlordd's fact, `links` its pull requests. */
function task(
  id: string,
  slug: string,
  title: string,
  over: {
    readonly session?: string | null;
    readonly waiting?: Record<string, unknown>;
    readonly links?: unknown[];
    readonly progress?: number;
    readonly summary?: string;
    readonly blockedBy?: readonly { slot: number; slug: string; reason: string }[];
  },
) {
  const { waiting: _, ...rest } = BASE;
  return {
    ...rest,
    blocked_by: over.blockedBy ?? [],
    project: null,
    id,
    links: over.links ?? [],
    session: over.session === undefined ? "Cy" : over.session,
    slug,
    title,
    ...(over.waiting === undefined ? {} : { waiting: over.waiting }),
    watcher: {
      ...BASE.watcher,
      error: null,
      last_ok: "2027-01-15T08:00:10Z",
      stale: false,
      state:
        over.progress === undefined || BASE.watcher?.state == null
          ? null
          : {
              ...BASE.watcher.state,
              progress: over.progress,
              summary: over.summary ?? BASE.watcher.state.summary,
            },
    },
  };
}

/** Bob's pending ask: `cache-bust` is Bob's current task, so its row leads with "Asks you". */
const BOB_ASK = {
  call: null,
  created: "2027-01-15T08:00:12Z",
  html: "<form><p>Ship the warm or the plain version?</p></form>",
  id: 7,
  session: "Bob",
  slug: "cache-bust",
  urgent: null,
};

const ASKED = task("A1", "cache-bust", "Reword the onboarding email", {
  progress: 0.3,
  session: "Bob",
  summary: "Drafted two versions; asked which one to send.",
  waiting: {
    detail: "Bob asked you something: answer its ask.",
    kind: "ask",
    text: "Waiting on your answer",
  },
});

const LONG_REPO = task("A2", "runmate-prod", "Give runmate write access to the prod database", {
  links: [
    taskLink(51, "les-sherpas/sherpas-infrastructure", {
      checks: withRuns({ fail: [], pass: 4, pending: 2 }),
      pr: 928,
      slot: 1131,
      slot_state: "preparing",
    }),
  ],
  progress: 0.65,
  summary: "Policy written and planned; CI applies it on a scratch account.",
  waiting: {
    detail: "#928's checks run on its head.",
    kind: "ci_running",
    text: "CI running · #928",
  },
});

const SLOT = task("A3", "parole-84", "Retry the Slack send on a 502", {
  links: [
    taskLink(52, "les-sherpas/parole", {
      checks: withRuns({ fail: [], pass: 6, pending: 0 }),
      pr: 84,
      slot: 1131,
      slot_state: "ready",
    }),
  ],
  progress: 0.9,
  summary: "Backoff in place; the gate is green and the slot is ready.",
  waiting: {
    detail: "#84 is ready and waits for the orchestrator to call it.",
    kind: "merge_call",
    text: "Ready to call · #84",
  },
});

const NO_PR = task("A4", "brief-copy", "Draft the brief for the pricing page", {
  progress: 0.15,
  summary: "Reading the three competitor pages before writing.",
});

const BLOCKED = task("A5", "train-verbs", "Rename the merge train verbs", {
  blockedBy: [
    { reason: "no PR for 3h 10m", slot: 959, slug: "recordings-to-gcs" },
    { reason: "CI red: rust", slot: 961, slug: "node-protocol-v2" },
  ],
  links: [
    taskLink(53, "les-sherpas/overlord", {
      checks: withRuns({
        fail: [{ log: null, name: "lint", step: "biome", url: "https://ci.example/1" }],
        pass: 5,
        pending: 0,
      }),
      pr: 1204,
      slot: 1205,
      slot_state: "preparing",
    }),
  ],
  progress: 0.7,
  summary: "Renamed; lint fails on an unused import, and the slot waits behind two others.",
  waiting: {
    detail: "#1204's lint check failed: biome.",
    kind: "ci_failing",
    text: "CI failing · #1204 · lint",
  },
});

const WAITING = task("A6", "billing-client", "Call the new billing API", {
  progress: 0.4,
  summary: "Client written; waits on the API task.",
  waiting: {
    detail: "Needs the billing API live first.",
    kind: "dep",
    text: "Waits on billing-api",
    ticket: "billing-api",
  },
});

/** Six more of the everyday shapes, for a page of twelve. */
const MORE = [
  task("A7", "asset-cache", "Find why the asset cache misses", {
    progress: 0.2,
    session: "Ann",
    summary: "Reading the cache keys and the CDN logs.",
  }),
  task("A8", "node-docs", "Document the node approval flow", {
    progress: 0.55,
    summary: "Drafted the section; ended its turn.",
    waiting: {
      detail: "Cy finished its turn and holds the ticket; nothing it said it waits for.",
      kind: "unknown",
      text: "Waiting on: unknown",
    },
  }),
  task("A9", "queued-export", "Export the invoices as CSV", {
    session: null,
    waiting: {
      detail: "Nobody holds it yet: it waits to be handed to a session.",
      kind: "unassigned",
      text: "Not given to a session yet",
    },
  }),
  task("A10", "front-login", "Drop the old login route", {
    links: [
      taskLink(54, "les-sherpas/sherpas-front-static", {
        checks: withRuns({ fail: [], pass: 9, pending: 0 }),
        pr: 412,
        slot: 88,
        slot_state: "called",
      }),
      taskLink(55, "les-sherpas/sherpas-api", { pr: 6360, state: "merged" }),
    ],
    progress: 1,
    summary: "Done; the front pull request is called to merge.",
  }),
  task(
    "A11",
    "transcript-cap",
    "Cap the transcript at 10k lines so the chat stays fast on long sessions",
    {
      links: [
        taskLink(56, "les-sherpas/overlord", {
          checks: withRuns({ fail: [], pass: 2, pending: 5, queued: 2 }),
          pr: 1210,
        }),
      ],
      progress: 0.75,
      summary:
        "Capped the buffer at 10k lines, kept the scroll position across the cut, and moved the older lines behind a Load earlier button; the slot waits for CI.",
    },
  ),
  task("A12", "dpa-residency", "Turn on the EU data residency", {
    progress: 0.5,
    summary: "Code ready behind a flag; parked until the DPA is signed.",
    waiting: {
      card: {
        clears: { kind: "hand", ref: "user" },
        detail: null,
        done_button: false,
        id: "B57",
        kind: "parked",
        name: "parked",
        owner: "user",
        probe: null,
        prose: "the DPA with the host is signed",
        raised: "2027-01-15T08:00:00Z",
        raised_by: "Cy",
        rule: null,
        rung: 0,
        session: "Cy",
        slug: "dpa-residency",
        target: null,
        tone: "info",
      },
      detail: "A Blockers card holds it.",
      kind: "blocker",
      text: "parked",
    },
  }),
];

function snapshotWith(subjects: readonly unknown[]): Snapshot {
  return snapshotOf({
    ...fixture,
    asks: [BOB_ASK],
    table: { ...fixture.table, subjects },
  });
}

const ONE = snapshotWith([LONG_REPO]);
const TWELVE = snapshotWith([ASKED, LONG_REPO, SLOT, NO_PR, BLOCKED, WAITING, ...MORE]);

/** The page with its view and open ticket held in state, as the route holds them in the URL. */
function Page({ snapshot }: { readonly snapshot: Snapshot }) {
  const [view, setView] = useState(TICKETS_VIEW);
  const [shown, setShown] = useState<string | null>(null);
  return (
    <TicketsPage
      hrefOf={() => "#"}
      hrefOfTicket={() => "#"}
      now={NOW}
      onView={setView}
      open={fn()}
      project="/test/workspace"
      readAt={NOW}
      show={setShown}
      shown={shown}
      snapshot={snapshot}
      view={view}
    />
  );
}

const meta = {
  args: { snapshot: TWELVE },
  component: Page,
  decorators: [withDockFrame, withPage, withDock],
  parameters: { api: { "GET /api/snapshot": TWELVE }, layout: "fullscreen" },
  title: "Pages/Sessions/TaskCell",
} satisfies Meta<typeof Page>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * The row's contract on the rendered table: one Task column (no Status, no Progress), every control of the state and
 * checks lines outside the row's link (a control inside an `<a>` is invalid HTML and a second click target), and the
 * meter on the same line as the status chip.
 */
async function rowContract(canvasElement: HTMLElement) {
  const table = within(canvasElement).getByRole("table");
  const headers = within(table)
    .getAllByRole("columnheader")
    .map((h) => h.textContent?.trim() ?? "");
  await expect(headers.some((h) => /^Status/u.test(h))).toBe(false);
  await expect(headers.some((h) => /^Progress/u.test(h))).toBe(false);
  for (const link of table.querySelectorAll("a[data-primary]")) {
    await expect(link.querySelector("a, button, [data-slot=task-status]")).toBeNull();
  }
  for (const line of table.querySelectorAll("[data-slot=task-state-line]")) {
    const chip = line.querySelector("[data-slot=task-status]");
    const meter = line.querySelector("[data-slot=task-meter]");
    if (chip !== null && meter !== null) {
      const top = (el: Element) => el.getBoundingClientRect();
      await expect(
        Math.abs(top(chip).top + top(chip).height / 2 - (top(meter).top + top(meter).height / 2)),
      ).toBeLessThan(2);
    }
  }
}

/** One task alone: a long repository name with its merge slot, CI running. */
export const OneTask: Story = {
  args: { snapshot: ONE },
  play: async ({ canvasElement }) => rowContract(canvasElement),
};

/** Twelve tasks: asked, a long repository name, a slot ready, no pull request, blocked, waiting, and six everyday rows. */
export const TwelveTasks: Story = {
  play: async ({ canvasElement }) => rowContract(canvasElement),
};

/** The twelve in the dark. */
export const TwelveTasksDark: Story = { globals: { theme: "dark" } };

/** The twelve on a phone: PR and age fold under the summary. */
export const TwelveTasksOnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
