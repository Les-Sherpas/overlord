/**
 * Synthetic boards for the Tasks graph: the design mockup's night of 2026-12-18/19 (every name, number and pull request
 * made up) in the API's own shapes, at 10, 30 and 60 open tasks. Each task's status chip comes out of the real derivation
 * (`subjectRow`, `taskStatusKeyOf`) from the facts overlordd would serve: its session's turn and pane, its `waiting`, its
 * Blockers cards and its merge slot.
 */

import type {
  AskJson,
  BlockerJson,
  ClearsJson,
  LinkChecks,
  SlotRow,
  Snapshot,
  StatusSession,
  TableTicket,
  TaskLink,
  WaitingOn,
} from "@overlord/api/client/types.gen";
import type { TaskStatusKey } from "@overlord/core/sessions/taskStatus";
import { SNAPSHOT } from "../fixtures";

export type GraphFixtureSize = 10 | 30 | 60;

/** The board's "now": every time below is minutes from it. */
const BASE = Date.parse("2026-12-19T02:10:00Z");
const at = (minutes: number): string => new Date(BASE + minutes * 60_000).toISOString();

const OWNER = "les-sherpas";
const repoPath = (repo: string): string => `/home/loup/code/${repo}`;

/** What a card waits on when it is not another ticket (`BlockerJson.clears`). */
type GateId = "you" | "checks" | "t0300" | "t0315" | "run504";

const GATES: Readonly<
  Record<GateId, { readonly name: string; readonly clears: ClearsJson; readonly prose: string }>
> = {
  checks: {
    clears: { kind: "checks", ref: null },
    name: "wait-pr-checks-done",
    prose: "Waits for the checks on its pull request to finish.",
  },
  run504: {
    clears: { kind: "run", ref: "https://ci.les-sherpas.dev/repos/12/pipeline/504" },
    name: "wait-run-done",
    prose: "Waits for the écluse CI run #504 to end.",
  },
  t0300: {
    clears: { kind: "time", ref: at(50) },
    name: "wait-datetime-reached",
    prose: "Waits for the 03:00 maintenance window.",
  },
  t0315: {
    clears: { kind: "time", ref: at(65) },
    name: "wait-datetime-reached",
    prose: "Waits until 03:15, after the nightly backup.",
  },
  you: {
    clears: { kind: "hand", ref: "user" },
    name: "wait-user",
    prose: "Waits for your answer.",
  },
};

type Project = "ecluse" | "parole" | "graph" | "whereby" | "design";

const PROJECTS: Readonly<Record<Project, string>> = {
  design: "Improve design",
  ecluse: "écluse standalone",
  graph: "Tasks graph",
  parole: "Parole go-live",
  whereby: "Retire Whereby",
};

/** One task of the mockup: `started` and `eta` in minutes from now, `slot.pos` its place in the mock's merge queue. */
type MockTask = {
  slug: string;
  title: string;
  repo: string | null;
  project: Project | null;
  status: TaskStatusKey;
  cond: string | null;
  pr?: number;
  slot?: { readonly no: number; readonly pos: number };
  files?: readonly string[];
  after?: { readonly slug: string; readonly file: string; readonly renumbered: boolean };
  deps?: readonly string[];
  depKind?: "queued";
  gates?: readonly GateId[];
  follows?: string;
  progress: number;
  started: number;
  eta: number | null;
};

const MIG = "crates/overlord-db/src/migrations.rs";

const CORE: readonly MockTask[] = [
  // the migrations.rs merge chain #331 → #342 → #341 → #328 → #340
  {
    cond: "1st in line",
    eta: 12,
    files: [MIG, "crates/overlord/src/swarm/status.rs"],
    pr: 331,
    progress: 0.95,
    project: "graph",
    repo: "overlord",
    slot: { no: 214, pos: 1 },
    slug: "slot-claims-api",
    started: -420,
    status: "merge",
    title: "Serve migration claims on SlotRow",
  },
  {
    after: { file: "migrations.rs", renumbered: true, slug: "slot-claims-api" },
    cond: "after #331: both change migrations.rs",
    eta: 30,
    files: [MIG, "crates/overlord/src/store/tickets.rs"],
    pr: 342,
    progress: 0.9,
    project: "graph",
    repo: "overlord",
    slot: { no: 221, pos: 2 },
    slug: "ticket-follows-column",
    started: -300,
    status: "merge",
    title: "Store follows on tickets",
  },
  {
    after: { file: "migrations.rs", renumbered: true, slug: "ticket-follows-column" },
    cond: "until checks pass on #341",
    eta: 50,
    files: [MIG, "crates/overlord/src/idleness/json.rs"],
    gates: ["run504"],
    pr: 341,
    progress: 0.8,
    project: null,
    repo: "overlord",
    slot: { no: 219, pos: 3 },
    slug: "blocker-history",
    started: -380,
    status: "checks",
    title: "Keep cleared blocker cards",
  },
  {
    after: { file: "migrations.rs", renumbered: false, slug: "blocker-history" },
    cond: "clippy failed on #328",
    eta: 75,
    files: [MIG, "crates/overlord/src/store/task_deps.rs"],
    pr: 328,
    progress: 0.7,
    project: "graph",
    repo: "overlord",
    slot: { no: 205, pos: 4 },
    slug: "task-deps-resolved",
    started: -610,
    status: "checks-red",
    title: "Serve resolved task_deps",
  },
  {
    after: { file: "migrations.rs", renumbered: false, slug: "task-deps-resolved" },
    cond: "until checks pass on #340",
    eta: 95,
    files: [MIG, "crates/overlord/src/merge/train.rs"],
    gates: ["checks"],
    pr: 340,
    progress: 0.75,
    project: null,
    repo: "overlord",
    slot: { no: 217, pos: 5 },
    slug: "merge-train-ttl",
    started: -350,
    status: "checks",
    title: "Expire idle merge trains",
  },
  // Parole go-live: parole + iac-platform
  {
    cond: "waits on 3 tasks",
    deps: ["parole-web-default-origin", "parole-transcription", "parole-mcp-server"],
    eta: 240,
    progress: 0.3,
    project: "parole",
    repo: "iac-platform",
    slug: "parole-go-live",
    started: -900,
    status: "task",
    title: "Parole go-live",
  },
  {
    cond: "1st in line",
    eta: 10,
    files: ["src/server.ts", "web/vite.config.ts"],
    pr: 57,
    progress: 0.95,
    project: "parole",
    repo: "parole",
    slot: { no: 222, pos: 1 },
    slug: "parole-web-default-origin",
    started: -200,
    status: "merge",
    title: "Default origin for the web app",
  },
  {
    cond: null,
    eta: 140,
    progress: 0.55,
    project: "parole",
    repo: "parole",
    slug: "parole-transcription",
    started: -150,
    status: "working",
    title: "Stream transcription to the client",
  },
  {
    after: { file: "server.ts", renumbered: false, slug: "parole-web-default-origin" },
    cond: "until checks pass on #59",
    eta: 40,
    files: ["src/server.ts", "src/mcp/index.ts"],
    pr: 59,
    progress: 0.8,
    project: "parole",
    repo: "parole",
    slot: { no: 223, pos: 2 },
    slug: "parole-mcp-server",
    started: -260,
    status: "checks",
    title: "MCP server for Parole",
  },
  // documentalist ticket continuing a closed one
  {
    cond: null,
    eta: 90,
    follows: "tasks-graph-design",
    progress: 0.4,
    project: "graph",
    repo: null,
    slug: "tasks-graph-design-2",
    started: -40,
    status: "working",
    title: "Tasks graph: real node-and-edge layouts",
  },
  // écluse standalone: 4 tickets across ecluse, overlord, sherpas-gitops, sherpas-infrastructure
  {
    cond: "until its CI run ends",
    eta: 35,
    files: ["Cargo.toml", "src/main.rs"],
    gates: ["run504"],
    pr: 12,
    progress: 0.85,
    project: "ecluse",
    repo: "ecluse",
    slot: { no: 224, pos: 1 },
    slug: "ecluse-standalone-build",
    started: -330,
    status: "checks",
    title: "Build écluse as a standalone binary",
  },
  {
    cond: "waits on ecluse-standalone-build",
    deps: ["ecluse-standalone-build"],
    eta: 180,
    progress: 0.2,
    project: "ecluse",
    repo: "overlord",
    slug: "ecluse-batch-mode",
    started: -120,
    status: "task",
    title: "Batch mode for écluse calls",
  },
  {
    cond: "until checks pass on #88",
    eta: 60,
    files: [".woodpecker/build.yml"],
    follows: "ecluse-ci-cache",
    gates: ["checks"],
    pr: 88,
    progress: 0.8,
    project: "ecluse",
    repo: "sherpas-gitops",
    slug: "ecluse-skip-redundant-build",
    started: -240,
    status: "checks",
    title: "Skip the redundant image build",
  },
  {
    cond: "until 03:00 (maintenance window)",
    deps: ["ecluse-standalone-build"],
    eta: 120,
    gates: ["t0300"],
    progress: 0.5,
    project: "ecluse",
    repo: "sherpas-infrastructure",
    slug: "ecluse-old-lane-cleanup",
    started: -100,
    status: "condition",
    title: "Remove the old merge lane",
  },
  // the rest of tonight's board
  {
    cond: "until you approve the rule change",
    eta: 20,
    gates: ["you"],
    pr: 351,
    progress: 0.9,
    project: null,
    repo: "overlord",
    slug: "guard-eval-git-config",
    started: -500,
    status: "you",
    title: "Refuse eval code that sets git config",
  },
  {
    cond: "until you answer the copy question",
    eta: 60,
    gates: ["you"],
    progress: 0.6,
    project: "design",
    repo: "sherpas-front-static",
    slug: "front-promo-banner",
    started: -700,
    status: "you",
    title: "Promo banner copy for January",
  },
  {
    cond: "session down for 41m",
    eta: null,
    progress: 0.35,
    project: null,
    repo: "mimic",
    slug: "mimic-provider-retry",
    started: -720,
    status: "stuck",
    title: "Retry provider 529s with backoff",
  },
  {
    cond: "idle 25m",
    eta: 60,
    progress: 0.5,
    project: null,
    repo: "oh-my-pi",
    slug: "omp-eval-timeout",
    started: -480,
    status: "idle",
    title: "Eval cells keep their deadline",
  },
  {
    cond: null,
    eta: 150,
    progress: 0.25,
    project: "graph",
    repo: "overlord",
    slug: "web-snapshot-topics",
    started: -60,
    status: "working",
    title: "SSE topics per ticket and slot",
  },
  {
    cond: "parked until you pick a node",
    eta: null,
    progress: 0.1,
    project: null,
    repo: "overlord",
    slug: "node-placement-ui",
    started: -1300,
    status: "parked",
    title: "Move a session to another node",
  },
  {
    cond: "queued behind web-snapshot-topics",
    depKind: "queued",
    deps: ["web-snapshot-topics"],
    eta: 200,
    progress: 0,
    project: null,
    repo: "vigie",
    slug: "vigie-digest",
    started: -20,
    status: "not-started",
    title: "Morning digest for Vigie",
  },
  {
    cond: "until 03:15",
    eta: 80,
    gates: ["t0315"],
    progress: 0.3,
    project: null,
    repo: "overlord-ansible",
    slug: "nightly-backup-check",
    started: -90,
    status: "condition",
    title: "Check the nightly backup restores",
  },
];

/** Closed tickets open ones follow: drawn as ghosts at the start of a continues edge. */
const CLOSED: readonly {
  readonly slug: string;
  readonly title: string;
  readonly repo: string | null;
  readonly project: Project;
  readonly closedAt: number;
  readonly started: number;
}[] = [
  {
    closedAt: -780,
    project: "graph",
    repo: null,
    slug: "tasks-graph-design",
    started: -1500,
    title: "Design: graph view of Tasks",
  },
  {
    closedAt: -400,
    project: "ecluse",
    repo: "sherpas-gitops",
    slug: "ecluse-ci-cache",
    started: -1100,
    title: "Cache écluse CI layers",
  },
];

/** Fillers to reach 30 and 60 open tasks: slug, title, repo, project. */
const FILL_TITLES: readonly (readonly [string, string, string, Project | null])[] = [
  ["whereby-room-removal", "Remove Whereby room creation", "sherpas-api", "whereby"],
  ["whereby-front-cleanup", "Drop the Whereby embed", "sherpas-front-static", "whereby"],
  ["whereby-secret-rotation", "Delete the Whereby API secret", "sherpas-gitops", "whereby"],
  ["whereby-meet-links", "Send Meet links in reminders", "sherpas-api", "whereby"],
  ["design-tokens-density", "Density token for tables", "overlord", "design"],
  ["design-empty-states", "Empty states on Messages", "overlord", "design"],
  ["design-front-buttons", "Backpack buttons on checkout", "sherpas-front-static", "design"],
  ["api-invoice-pdf", "Invoice PDF line items", "sherpas-api", null],
  ["api-slot-search-index", "Index tutor slot search", "sherpas-api", null],
  ["front-tutor-filters", "Tutor list filters on mobile", "sherpas-front-static", null],
  ["gitops-preview-ttl", "Expire preview envs after 3 days", "sherpas-gitops", null],
  ["mimic-cost-report", "Weekly cost report per model", "mimic", null],
  ["overlord-ask-reminders", "Remind unanswered asks", "overlord", null],
  ["overlord-dock-resize", "Remember the dock width", "overlord", "design"],
  ["parole-speaker-labels", "Speaker labels in transcripts", "parole", "parole"],
  ["ecluse-metrics", "Expose écluse queue metrics", "ecluse", "ecluse"],
  ["api-refund-webhook", "Stripe refund webhook retries", "sherpas-api", null],
  ["front-lighthouse", "Lighthouse budget in CI", "sherpas-front-static", null],
  ["overlord-backup-verify", "Verify backups after write", "overlord", null],
  ["api-family-merge", "Merge duplicate family accounts", "sherpas-api", null],
  ["gitops-renovate-groups", "Group Renovate PRs by stack", "sherpas-gitops", null],
  ["overlord-cron-jitter", "Jitter cron starts", "overlord", null],
  ["front-faq-schema", "FAQ structured data", "sherpas-front-static", null],
  ["mimic-model-aliases", "Model aliases per role", "mimic", null],
  ["api-lesson-reminder-tz", "Reminders in the family's timezone", "sherpas-api", null],
  ["overlord-pins-search", "Search pinned notes", "overlord", null],
  ["parole-vad-tuning", "Tune voice activity detection", "parole", "parole"],
  ["front-sitemap-split", "Split the sitemap by city", "sherpas-front-static", null],
  ["api-tutor-payout-batch", "Batch tutor payouts", "sherpas-api", null],
  ["overlord-lens-errors", "Show a lens script's last error", "overlord", "design"],
  ["gitops-staging-db-reset", "Nightly staging DB reset", "sherpas-gitops", null],
  ["overlord-merge-eta", "ETA on the merge board", "overlord", "graph"],
  ["api-search-ranking", "Rank tutors by response time", "sherpas-api", null],
  ["front-checkout-copy", "Checkout copy review", "sherpas-front-static", "design"],
  ["mimic-stream-resume", "Resume dropped streams", "mimic", null],
  ["overlord-settings-diff", "Show what a setting change did", "overlord", null],
  ["api-gdpr-export", "GDPR export as one zip", "sherpas-api", null],
  ["front-image-cdn", "Serve tutor photos from the CDN", "sherpas-front-static", null],
];

const FILL_STATUS: readonly TaskStatusKey[] = [
  "working",
  "working",
  "checks",
  "merge",
  "merge",
  "you",
  "working",
  "condition",
  "idle",
  "checks",
  "checks",
  "not-started",
  "working",
  "checks-red",
  "merge",
  "task",
];

function filler(i: number): MockTask {
  const [slug = "", title = "", repo = "", project = null] =
    FILL_TITLES[i % FILL_TITLES.length] ?? [];
  const status = FILL_STATUS[i % FILL_STATUS.length] ?? "working";
  const t: MockTask = {
    cond: null,
    eta: 30 + ((i * 47) % 200),
    progress: ((i * 37) % 90) / 100 + 0.05,
    project,
    repo,
    slug,
    started: -60 - ((i * 113) % 1200),
    status,
    title,
  };
  const pr = 400 + i;
  switch (status) {
    case "checks":
      return { ...t, cond: `until checks pass on #${pr}`, pr };
    case "merge": {
      const pos = 2 + (i % 3);
      return { ...t, cond: `${pos}th in line`, pr, slot: { no: 300 + i, pos } };
    }
    case "checks-red":
      return { ...t, cond: "clippy fails", pr };
    case "you":
      return { ...t, cond: "until you answer", gates: ["you"] };
    case "condition":
      return { ...t, cond: "until 03:00", gates: ["t0300"] };
    case "idle":
      return { ...t, cond: "idle 12m" };
    case "not-started":
      return { ...t, cond: "not started" };
    default:
      return t;
  }
}

/** The open tasks at `n`, with the fillers' links among themselves (the mock's `board`), and the ghosts they follow. */
function board(n: number): { readonly open: MockTask[]; readonly ghosts: typeof CLOSED } {
  const open = CORE.slice(0, Math.min(n, CORE.length)).map((t) => ({ ...t }));
  for (let i = 0; open.length < n; i++) {
    open.push(filler(i));
  }
  const bySlug = new Map(open.map((t) => [t.slug, t]));
  const link = (a: string, b: string, kind: string) => {
    const x = bySlug.get(a);
    if (x === undefined || !bySlug.has(b)) {
      return;
    }
    if (kind === "dep") {
      x.deps = [...(x.deps ?? []), b];
      x.status = "task";
      x.cond = `waits on ${b}`;
    } else {
      x.after = { file: kind, renumbered: false, slug: b };
    }
  };
  link("whereby-front-cleanup", "whereby-room-removal", "dep");
  link("whereby-secret-rotation", "whereby-front-cleanup", "dep");
  link("whereby-meet-links", "whereby-room-removal", "dep");
  link("design-front-buttons", "design-tokens-density", "dep");
  link("api-refund-webhook", "api-invoice-pdf", "billing/stripe.ts");
  link("overlord-merge-eta", "ticket-follows-column", "dep");
  link("parole-speaker-labels", "parole-transcription", "dep");
  link("ecluse-metrics", "ecluse-standalone-build", "src/main.rs");
  link("api-family-merge", "api-gdpr-export", "dep");
  for (const t of open) {
    if (t.deps !== undefined) {
      t.deps = t.deps.filter((d) => bySlug.has(d));
    }
    if (t.after !== undefined && !bySlug.has(t.after.slug)) {
      delete t.after;
    }
  }
  // A merge-after edge is the order of two slots: both ends of one hold a pull request in the queue. The mock links two
  // fillers this way that have none; give them one, sorted after every slot the mock placed.
  for (const t of open) {
    if (t.after === undefined) {
      continue;
    }
    for (const end of [bySlug.get(t.after.slug), t]) {
      if (end !== undefined && end.slot === undefined) {
        const i = open.indexOf(end);
        end.pr ??= 400 + i;
        end.slot = { no: 300 + i, pos: 9 };
        end.files ??= [t.after.file];
      }
    }
  }
  const ghosts = CLOSED.filter((c) => open.some((t) => t.follows === c.slug));
  return { ghosts, open };
}

/** Workers' names, one per running ticket; past the list they take a number. */
const NAMES = [
  "Ada",
  "Bea",
  "Cal",
  "Dot",
  "Eli",
  "Fay",
  "Gus",
  "Hal",
  "Ivy",
  "Jo",
  "Kit",
  "Lou",
  "Max",
  "Ned",
  "Oz",
];
const sessionName = (i: number): string =>
  `${NAMES[i % NAMES.length]}${i < NAMES.length ? "" : `-${Math.floor(i / NAMES.length) + 1}`}`;

const NO_CHECKS: LinkChecks = { fail: [], head: null, ignored: 0, pass: 0, pending: 0, runs: [] };

/** A head sha that reads like one, the same for the same pull request every time. */
const sha = (n: number): string =>
  (n * 2_654_435_761).toString(16).padStart(8, "0").slice(-8).repeat(5);

/** The checks a task's pull request shows: failing on clippy, running, or green. */
function checksOf(t: MockTask, pr: number): LinkChecks {
  const head = sha(pr).slice(0, 8);
  const at = (BASE + t.started * 60_000) / 1000;
  if (t.status === "checks-red") {
    return {
      fail: [
        {
          log: "error: this `if` has identical blocks\n  --> crates/overlord/src/store/task_deps.rs:88:5",
          name: "clippy",
          step: "linux-rust/clippy",
          url: `https://ci.les-sherpas.dev/repos/3/pipeline/${pr}`,
        },
      ],
      head,
      ignored: 0,
      pass: 9,
      pending: 0,
      runs: [],
    };
  }
  if (t.status === "checks") {
    return { ...NO_CHECKS, head, pass: 6, pending: 3, runs: [] };
  }
  return t.pr === undefined || at === 0 ? NO_CHECKS : { ...NO_CHECKS, head, pass: 11 };
}

/** The ticket's merge slot in its repo's queue, with its place there filled once the board is built. */
type SlotDraft = { readonly task: MockTask; readonly repo: string; readonly no: number };

/**
 * `size` open tasks of the mock board as a snapshot: the tickets, their Blockers cards, merge slots and sessions in place
 * of the fixture's. With `projects`, every ticket carries `project` and `follows`, and the snapshot `projects`: fields
 * the API types do not name yet, so they ride as extra keys.
 */
export function graphSnapshot(
  size: GraphFixtureSize,
  opts: { readonly projects?: boolean } = {},
): Snapshot {
  const { open, ghosts } = board(size);
  const bySlug = new Map(open.map((t) => [t.slug, t]));

  // Sessions: one per ticket that is worked, a queued ticket behind its dep's session, none for an unassigned one.
  const sessionOf = new Map<string, string>();
  const sessions: StatusSession[] = [];
  for (const t of open) {
    if (t.status === "not-started") {
      continue;
    }
    const name = sessionName(sessions.length);
    sessionOf.set(t.slug, name);
    sessions.push({
      agent: "overlord",
      bound: false,
      home: null,
      idle: false,
      joined: null,
      name,
      pane: `p${sessions.length + 1}`,
      pane_gone: t.status === "stuck",
      profile: "worker",
      status: t.status === "stuck" ? null : t.status === "working" ? "working" : "idle",
      tab: `t${sessions.length + 1}`,
    });
  }
  for (const t of open) {
    const ahead = t.depKind === "queued" ? t.deps?.[0] : undefined;
    const behind = ahead === undefined ? undefined : sessionOf.get(ahead);
    if (behind !== undefined) {
      sessionOf.set(t.slug, behind);
    }
  }

  // Blockers: a wait-task link per dependency, a card per gate.
  let card = 100;
  const blockers: BlockerJson[] = [];
  const cardsOf = new Map<string, BlockerJson[]>();
  for (const t of open) {
    const session = sessionOf.get(t.slug) ?? null;
    const raised = at(Math.min(-5, t.started + 10));
    for (const dep of t.deps ?? []) {
      blockers.push({
        clears: { kind: "task", ref: dep },
        detail: null,
        done_button: false,
        will_not_fire: null,
        id: `B${card++}`,
        kind: "wait-task",
        name: "wait-task",
        owner: null,
        probe: null,
        prose: `Waits on ${dep}: ${t.depKind === "queued" ? "queued behind it" : "it builds on that work"}`,
        raised,
        raised_by: session ?? "Lead",
        rule: null,
        rung: 0,
        session,
        slug: t.slug,
        target: dep,
        tone: "info",
      });
    }
    const own: BlockerJson[] = [];
    for (const g of t.gates ?? []) {
      const gate = GATES[g];
      own.push({
        clears: gate.clears,
        detail: null,
        done_button: gate.clears.kind === "hand",
        will_not_fire: null,
        id: `B${card++}`,
        kind: "wait",
        name: gate.name,
        owner: gate.clears.kind === "hand" ? "user" : null,
        probe: null,
        prose: gate.prose,
        raised,
        raised_by: session ?? "Lead",
        rule: null,
        rung: 0,
        session,
        slug: t.slug,
        target: gate.clears.kind === "hand" ? null : gate.clears.ref,
        tone: "info",
      });
    }
    if (t.status === "parked") {
      // A parked ticket's card clears by hand, the user's (`card_clears`): picking the node is theirs.
      own.push({
        clears: { kind: "hand", ref: "user" },
        detail: null,
        done_button: true,
        will_not_fire: null,
        id: `B${card++}`,
        kind: "parked",
        name: "parked",
        owner: "user",
        probe: null,
        prose: "Parked until you pick the node its session moves to.",
        raised,
        raised_by: session ?? "Lead",
        rule: null,
        rung: 0,
        session,
        slug: t.slug,
        target: null,
        tone: "info",
      });
    }
    cardsOf.set(t.slug, own);
    blockers.push(...own);
  }

  // Merge slots: by repo#base, in the mock's order, then by slot number.
  const drafts: SlotDraft[] = open.flatMap((t) =>
    t.slot === undefined || t.repo === null
      ? []
      : [{ no: t.slot.no, repo: `${OWNER}/${t.repo}`, task: t }],
  );
  const position = new Map<number, number>();
  // Fillers (slot numbers from 300) queue behind the mock's own slots, so its chain stays consecutive.
  for (const repo of new Set(drafts.map((d) => d.repo))) {
    const queue = drafts
      .filter((d) => d.repo === repo)
      .toSorted(
        (a, b) =>
          Number(a.no >= 300) - Number(b.no >= 300) ||
          (a.task.slot?.pos ?? 0) - (b.task.slot?.pos ?? 0) ||
          a.no - b.no,
      );
    for (const [i, d] of queue.entries()) {
      position.set(d.no, i + 1);
    }
  }
  const merge_slots: SlotRow[] = drafts.map(({ no, repo, task }) => {
    const pr = task.pr ?? null;
    const ahead = task.after === undefined ? undefined : bySlug.get(task.after.slug)?.slot?.no;
    const first = position.get(no) === 1;
    return {
      age_seconds: -task.started * 60,
      areas: [...(task.files ?? [])],
      base: "main",
      after: null,
      carried_by: null,
      carries: [],
      checks: checksOf(task, pr ?? no),
      default_base: "main",
      depends: ahead === undefined ? [] : [ahead],
      eta_minutes: task.eta,
      expires: null,
      head: sha(pr ?? no),
      hold: null,
      landed: null,
      migrations: null,
      off_default: false,
      position: position.get(no) ?? null,
      pr,
      repo,
      self_review:
        task.status === "merge"
          ? {
              findings: 0,
              session: sessionOf.get(task.slug) ?? "",
              sha: sha(pr ?? no),
              summary: "No finding left open.",
              tool: "omp-review",
              ts: (BASE + task.started * 60_000) / 1000,
            }
          : null,
      session: sessionOf.get(task.slug) ?? "",
      size: (task.files?.length ?? 0) > 1 ? "medium" : "small",
      slot: no,
      slug: task.slug,
      state: task.status === "merge" ? (first ? "ready" : "ordered") : "preparing",
      train: null,
      train_state: null,
      waiting:
        ahead === undefined || task.after === undefined
          ? ""
          : `after slot #${ahead}: both change ${task.files?.find((f) => f.endsWith(task.after?.file ?? "")) ?? task.after.file}`,
    };
  });

  const asks: AskJson[] = [];
  const subjects: TableTicket[] = open.map((t, i) => {
    const session = sessionOf.get(t.slug) ?? null;
    const waiting = waitingOf(t, cardsOf.get(t.slug) ?? [], session !== null);
    if (t.status === "you" && session !== null) {
      asks.push({
        call: null,
        created: at(t.started + Math.floor(-t.started / 2)),
        html: `<form><p>${t.cond ?? t.title}</p><label><input type="radio" name="go" value="yes" checked> Yes</label><label><input type="radio" name="go" value="no"> No</label></form>`,
        id: asks.length + 1,
        session,
        slug: t.slug,
        urgent: null,
      });
    }
    const links: TaskLink[] =
      t.pr === undefined || t.repo === null
        ? []
        : [
            {
              base: "main",
              branch: `feat/${t.slug}`,
              checks: checksOf(t, t.pr),
              link: 1000 + i,
              merge_sha: null,
              pr: t.pr,
              repo: `${OWNER}/${t.repo}`,
              self_review: merge_slots.find((s) => s.slot === t.slot?.no)?.self_review ?? null,
              slot: t.slot?.no ?? null,
              slot_state: merge_slots.find((s) => s.slot === t.slot?.no)?.state ?? null,
              state: "open",
              trunk: [],
              url: `https://github.com/${OWNER}/${t.repo}/pull/${t.pr}`,
            },
          ];
    return {
      all_merged: false,
      body: "",
      branch: t.repo === null ? null : `feat/${t.slug}`,
      closed: null,
      created: at(t.started),
      home: null,
      follows: null,
      id: null,
      level: "NONE",
      links,
      pane: null,
      repo: t.repo === null ? null : repoPath(t.repo),
      project: null,
      session,
      slug: t.slug,
      tab: null,
      title: t.title,
      watcher: {
        error: null,
        held: false,
        last_ok: at(-1),
        stale: false,
        state: {
          confidence: { reason: "The turns name the files it changes.", value: 0.7 },
          progress: t.progress,
          summary: t.cond ?? t.title,
          updated_at: at(-2),
          ...(t.eta === null ? {} : { remaining_minutes: t.eta }),
        },
      },
      worktree: t.repo === null ? null : `${repoPath(t.repo)}/.worktrees/${t.slug}`,
      ...(waiting === undefined ? {} : { waiting }),
    };
  });
  const closed: TableTicket[] = ghosts.map((g) => ({
    all_merged: true,
    body: "",
    branch: null,
    closed: at(g.closedAt),
    created: at(g.started),
    home: null,
    follows: null,
    id: null,
    level: "NONE",
    links: [],
    pane: null,
    repo: g.repo === null ? null : repoPath(g.repo),
    project: null,
    session: null,
    slug: g.slug,
    tab: null,
    title: g.title,
    worktree: null,
  }));

  const snapshot: Snapshot = {
    ...SNAPSHOT,
    asks,
    blockers,
    status: SNAPSHOT.status === null ? null : { ...SNAPSHOT.status, merge_slots, sessions },
    projects: [],
    // The Graph view's experimental flag on: these fixtures exist to draw it.
    sections: { ...SNAPSHOT.sections, graph: true },
    table: { ...SNAPSHOT.table, sessions: [], subjects: [...subjects, ...closed] },
  };
  if (opts.projects !== true) {
    return snapshot;
  }
  const meta = new Map<
    string,
    { readonly project: Project | null; readonly follows: string | null }
  >([
    ...open.map((t) => [t.slug, { follows: t.follows ?? null, project: t.project }] as const),
    ...ghosts.map((g) => [g.slug, { follows: null, project: g.project }] as const),
  ]);
  const projects = (Object.keys(PROJECTS) as Project[]).map((key) => {
    const mine = open.filter((t) => t.project === key);
    return {
      closed: null,
      key,
      open: mine.length,
      repos: [
        ...new Set(mine.flatMap((t) => (t.repo === null ? [] : [repoPath(t.repo)]))),
      ].toSorted(),
      title: PROJECTS[key],
    };
  });
  return {
    ...snapshot,
    projects,
    table: {
      ...snapshot.table,
      subjects: snapshot.table.subjects.map((s) => ({ ...s, ...meta.get(s.slug) })),
    },
  };
}

/**
 * What overlordd says `t` waits on, so its chip reads the mock's status; undefined for a ticket in a turn (the chip reads
 * its session) and for one whose session is down (the chip reads stuck from the pane).
 */
function waitingOf(
  t: MockTask,
  cards: readonly BlockerJson[],
  held: boolean,
): WaitingOn | undefined {
  const of = (
    kind: WaitingOn["kind"],
    detail: string,
    extra: Partial<WaitingOn> = {},
  ): WaitingOn => ({
    detail,
    kind,
    text: `Waiting on: ${kind}`,
    ...extra,
  });
  const cond = t.cond ?? t.title;
  const pr = t.pr === undefined ? "its pull request" : `#${t.pr}`;
  const byCard = (kind: ClearsJson["kind"]): WaitingOn | undefined => {
    const card = cards.find((c) => c.clears.kind === kind);
    return card === undefined
      ? undefined
      : of("blocker", `A card holds it: ${card.prose}`, { card });
  };
  switch (t.status) {
    case "working":
    case "done":
      return undefined;
    case "stuck":
      return of("session_gone", "Its session's pane is gone.");
    case "you":
      // A hand card alone reads "condition" (`cardKey`); the chip says "you" from the session's pending ask.
      return of("ask", `It waits for your answer: ${cond}.`);
    case "guard":
      return byCard("moved-on") ?? of("blocker", cond);
    case "checks-red":
      return of("ci_failing", `Checks fail on ${pr}: ${cond}.`);
    case "idle":
      return of("unknown", "Overlord can see no reason it waits. Ask its session where it stands.");
    case "checks":
      return byCard("run") ?? of("ci_running", `Checks run on ${pr}.`);
    case "merge":
      return t.slot?.pos === 1
        ? of("merge_call", `Slot #${t.slot.no} is next in line.`)
        : of("base_busy", `${cond}: main takes one merge at a time.`);
    case "task": {
      // A filler the mock marks "task" with no dependency waits on the slot it merges after.
      const ticket = t.deps?.[0] ?? t.after?.slug;
      return of(
        "dep",
        `It waits on ${ticket ?? "another task"}.`,
        ticket === undefined ? {} : { ticket },
      );
    }
    case "condition":
      return byCard("time") ?? of("blocker", cond);
    case "parked": {
      const parked = cards.find((c) => c.kind === "parked");
      return parked === undefined ? of("blocker", cond) : of("blocker", cond, { card: parked });
    }
    case "not-started":
      return held
        ? of("queued", `Queued behind ${t.deps?.[0] ?? "its session's current task"}.`, {
            ...(t.deps?.[0] === undefined ? {} : { ticket: t.deps[0] }),
          })
        : of("unassigned", "No session holds it yet.");
    default:
      return t.status satisfies never;
  }
}
