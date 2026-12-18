/** Fixtures the Tasks stories share: the fixture's rows, node sessions, and pull requests with CI runs. */

import type { SessionNode, Snapshot, TaskLink } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { type SubjectRow, subjectRow } from "@overlord/core/sessions/rows";
import { ticketFacts } from "@overlord/core/sessions/status";

export const SNAPSHOT: Snapshot = snapshotOf(fixture);

/** The ticket `slug`'s row as the Tasks page opens it, from `snapshot` (the fixture by default). */
export function rowOf(slug: string, snapshot: Snapshot = SNAPSHOT): SubjectRow {
  const subject = snapshot.table.subjects.find((s) => s.slug === slug);
  if (subject === undefined) {
    throw new Error(`no ticket ${slug} in the fixture`);
  }
  return subjectRow(subject, ticketFacts(snapshot), snapshot.asks);
}

/** A node that answers, its last load a few seconds old. */
export const ONLINE_NODE: SessionNode = {
  load_at: new Date(Date.now() - 8_000).toISOString(),
  load_average: 0.42,
  name: "laptop-work",
  online: true,
  parked: null,
  parked_since: null,
};

/** A node gone silent, its session parked. */
export const PARKED_NODE: SessionNode = {
  load_at: new Date(Date.now() - 480_000).toISOString(),
  load_average: 1.87,
  name: "server-eu",
  online: false,
  parked: "silent",
  parked_since: new Date(Date.now() - 430_000).toISOString(),
};

const NO_CHECKS = { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] };

/** Epoch seconds a few minutes before the story opens, so a running check's time reads as it would live. */
const NOW_S = Math.floor(Date.now() / 1000);

/**
 * `checks` with one run per check it counts: `pass` passed, `pending` running (the last `queued` of them not started),
 * each failed one; running ones started 4m ago and usually take 9m.
 */
export function withRuns(checks: {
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
export function taskLink(link: number, repo: string, over: Record<string, unknown> = {}) {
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
    trunk: [],
    url: pr === null ? null : `https://github.com/${repo}/pull/${pr}`,
    ...over,
  } as TaskLink;
}

/**
 * The PR column's links, one ticket each: a pending branch with its slot ordered, two repositories at once (one CI
 * failed, one running), an open pull request whose checks passed over its called slot, a merged one, and none planned.
 */
export const LINKS_BY_SLUG: Readonly<Record<string, TaskLink[]>> = {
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

/** `fix-login`'s history, the shape `GET /api/tickets/{slug}/history` answers: newest first, milestones and summmary
 * revisions with the patch that made them. */
export const HISTORY = {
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
export const LONG_HISTORY = {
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

/** A ticket with no history yet. */
export const NO_HISTORY = { entries: [], head: null, next_before: null };
