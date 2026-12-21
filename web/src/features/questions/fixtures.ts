/** Asks and approvals waiting on the owner, for the Questions stories. */
import type {
  AskJson,
  Lens,
  NodeApproval,
  Question,
  QuestionState,
  UserApproval,
} from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";

const PROJECT = "/test/workspace";
const MINUTE = 60_000;
const ago = (minutes: number) => new Date(Date.now() - minutes * MINUTE).toISOString();

export const DEPLOY =
  '<form><p>Billing v2 is merged. Deploy it to production now?</p><fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label><label><input type="radio" name="go" value="tonight"> Tonight, after 22:00</label></fieldset></form>';
export const KEY =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

export const ASKS: readonly AskJson[] = [
  { call: null, created: ago(120), html: DEPLOY, id: 2, session: "Lead", slug: null, urgent: null },
  {
    call: null,
    created: ago(60 * 30),
    html: KEY,
    id: 3,
    session: "Lead",
    slug: null,
    urgent: null,
  },
  {
    ...(fixture.asks[0] as AskJson),
    call: null,
    created: ago(15),
    slug: "billing-v2",
    urgent: "The release window closes at 18:00.",
  },
];

export const MERGE: UserApproval = {
  argv: ["merge", "admin", "ask", "--repo", "acme/overlord", "--pr", "142"],
  decided: null,
  id: 4,
  requested: ago(8),
  requester: "Lead",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge past the base branch policy is the user's yes",
  workspace: PROJECT,
};

export const BREW: NodeApproval = {
  command: '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"',
  command_sha256: "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a",
  decided: null,
  node: "nd_7f3a0c1e9b2d4a6f8e0c2b4d6f8a0c1e",
  node_name: "laptop-demo",
  request: "ap_01JF7Q8M2X3Y4Z5A6B7C8D9E0F",
  requested: ago(5),
  run_sent: false,
  script_sha256: null,
  session: "Ann",
  state: "pending",
  why: "Homebrew is not installed on this laptop.",
};

const option = (id: string, label: string, why: string | null = null) => ({ id, label, why });

/** One question of every template, as the `question` tool stores them: invented release, billing and deploy facts. */
export const GO_Q: Question = {
  context: [
    "PR #257 is merged and CI is green on `main`.",
    "The 12 **billing** tasks are done; see [the release notes](https://example.com/acme/overlord/releases/13.2.0).",
  ],
  id: "release-13-2",
  recommendation: "Go now: the window is quiet and the rollback is one command.",
  reversal: "`overlord release rollback 13.2.0`, about two minutes",
  sets_going: "Release 13.2.0 goes to production, API and web",
  template: "go",
  title: "Release 13.2.0 to production?",
};

export const CHOICE_Q: Question = {
  context: [
    "The staging copy measured all three last night.",
    "*Downtime* is the search being down.",
  ],
  id: "reindex-plan",
  options: [
    option("shadow", "Shadow, then switch", "No downtime, twice the disk for 6 h"),
    option("rolling", "Rolling by shard", "No downtime, mixed rankings for 9 h"),
    option("stop", "Stop and rebuild", "38 min of downtime, 2 h in all"),
  ],
  recommendation: "Shadow: the only plan with no downtime and no mixed rankings.",
  recommended: "shadow",
  template: "choice",
  title: "How should the catalogue search be re-indexed?",
};

/** A choice of five options: too many for a button row, so it opens in its reader. */
export const CHOICE_FIVE_Q: Question = {
  ...CHOICE_Q,
  id: "reindex-window",
  options: [
    option("mon", "Monday night"),
    option("tue", "Tuesday night"),
    option("wed", "Wednesday night", "Matches the billing freeze"),
    option("thu", "Thursday night"),
    option("fri", "Friday night"),
  ],
  recommended: "wed",
  title: "Which night should the re-index run?",
};

export const MULTI_Q: Question = {
  context: ["Three settings decide how the new queue behaves; each has a safe default."],
  decisions: [
    {
      id: "retries",
      options: [
        option("3", "3 retries"),
        option("5", "5 retries", "Slower to fail"),
        option("0", "None"),
      ],
      recommended: "3",
      title: "How many retries?",
    },
    {
      id: "backoff",
      options: [option("linear", "Linear"), option("expo", "Exponential", "Kinder to the API")],
      recommended: "expo",
      title: "Which backoff?",
    },
    {
      id: "dead",
      options: [option("keep", "Keep dead jobs 7 days"), option("drop", "Drop at once")],
      recommended: "keep",
      title: "What happens to dead jobs?",
    },
  ],
  id: "queue-settings",
  recommendation: null,
  template: "multi",
  title: "Settle the new job queue's behaviour",
};

export const VALUE_Q: Question = {
  context: ["The nightly export is capped; the current cap is 200."],
  default: "250",
  id: "export-cap",
  input: "number",
  label: "Rows per export",
  recommendation: "250 covers the largest account with room to spare.",
  template: "value",
  title: "What cap should the nightly export use?",
};

export const VALUE_DATE_Q: Question = {
  ...VALUE_Q,
  default: null,
  id: "freeze-end",
  input: "date",
  label: "Freeze ends on",
  recommendation: null,
  title: "When does the billing freeze end?",
};

export const DRAFT_Q: Question = {
  attachments: [
    { name: "release-13-2.png", url: "https://example.com/acme/overlord/release-13-2.png" },
    { name: "changelog.md", url: null },
  ],
  context: ["Posted as you, so read it once."],
  id: "release-post",
  recommendation: "Send as drafted: it names no customer.",
  template: "draft",
  text: "Release 13.2.0 is live: billing v2, faster search, and the new job queue. Rollback is one command if you see anything odd.",
  title: "Post the release note?",
  to: "#releases on Slack, as Loup",
};

export const DONE_Q: Question = {
  command: "op signin --account acme.1password.com",
  context: ["The vault is locked; only you can unlock it."],
  id: "unlock-vault",
  recommendation: null,
  template: "done",
  title: "Unlock the vault so the deploy can read its keys",
};

/** An ask on `question`, as the snapshot carries it: `call` is the question id, `html` its read-only render. */
export function questionAsk(question: Question, id: number, extra: Partial<AskJson> = {}): AskJson {
  return {
    call: question.id,
    created: ago(12),
    html: `<p>${question.title}</p>`,
    id,
    question,
    session: "Lead",
    slug: null,
    urgent: null,
    ...extra,
  };
}

/** A go question, as the Questions tab and its button stories carry it. */
export const GO_ASK: AskJson = questionAsk(GO_Q, 5);

/** How a fixture question's ask stands: open, not urgent, unanswered unless named. */
export type QuestionLensState = {
  readonly state?: QuestionState;
  readonly answer?: Record<string, unknown> | null;
  readonly urgent?: string | null;
};

/** A question as `GET /api/lenses/<id>` answers it: a chat lens of template `question`, its ask on row `row`. */
export function questionLens(
  question: Question,
  row: number,
  { state = "open", answer = null, urgent = null }: QuestionLensState = {},
): Lens {
  return {
    actions: [],
    created_ts: 1,
    html: `<p>${question.title}</p>`,
    id: question.id,
    placement: "chat",
    question: { answer, question, row, state, urgent },
    script: null,
    session: "Lead",
    set_by: "Lead",
    set_ts: 1,
    template: "question",
    title: question.title,
  };
}

const HOUR = 60 * MINUTE;

/** A plain two-option choice, which a list row answers in place while it is fresh. */
export const KEEP =
  '<form><p>Keep the old dashboard route for one more release?</p><label><input type="radio" name="keep" value="keep"> Keep</label><label><input type="radio" name="keep" value="remove"> Remove</label></form>';

/** A form with a table, a three-way choice and a free note: the reader's full-width case. */
export const ROLLOUT =
  '<form><p>The re-index of the catalogue search is ready. Three ways to roll it out, measured on the staging copy last night:</p><table><tr><th>Plan</th><th>Downtime</th><th>Duration</th><th>Risk</th></tr><tr><td>Shadow, then switch</td><td>none</td><td>6 h 10</td><td>low: twice the disk for 6 h</td></tr><tr><td>Rolling by shard</td><td>none</td><td>9 h 40</td><td>medium: mixed rankings</td></tr><tr><td>Stop and rebuild</td><td>38 min</td><td>2 h 05</td><td>high: search is down</td></tr></table><fieldset><legend>Plan</legend><label><input type="radio" name="plan" value="shadow" checked> Shadow, then switch</label><label><input type="radio" name="plan" value="rolling"> Rolling by shard</label><label><input type="radio" name="plan" value="stop"> Stop and rebuild</label></fieldset><label>Note <input type="text" name="note"></label></form>';

/** The lead\'s booldeck: seven flaky tests to keep or drop, each a yes/no card. */
export const TRIAGE =
  "<form><h3>Triage 7 flaky tests before the re-index merges</h3><booldeck>" +
  [
    "search_rank_ties",
    "index_swap_atomic",
    "billing_rounding",
    "export_csv_bom",
    "notify_digest_order",
    "shard_rebalance",
    "cache_warm_start",
  ]
    .map(
      (name) =>
        `<card name="${name}"><p>Quarantine ${name}?</p><p>Failed 3 of the last 40 runs.</p></card>`,
    )
    .join("") +
  "</booldeck></form>";

/** The Questions tab's world: every kind of ask and an approval, the ages the stories read (fresh, urgent, a day old). */
export const TAB_ASKS: readonly AskJson[] = [
  {
    call: null,
    created: ago(12),
    html: ROLLOUT,
    id: 21,
    session: "Lead",
    slug: null,
    urgent: "The staging copy expires at 18:00; after that the measurements must be run again.",
  },
  {
    call: null,
    created: ago(8),
    html: KEEP,
    id: 22,
    session: "Lead",
    slug: "billing-v2",
    urgent: null,
  },
  {
    call: null,
    created: ago(27 * 60),
    html: KEEP,
    id: 23,
    session: "Ann",
    slug: "dashboard-v3",
    urgent: null,
  },
  {
    call: "toolu_triage",
    created: ago(2 * 60),
    html: TRIAGE,
    id: 24,
    session: "Ivo",
    slug: "search-reindex",
    urgent: null,
  },
  { ...GO_ASK, id: 25, session: "Bob", slug: "billing-v2" },
  questionAsk(CHOICE_Q, 31, { created: ago(20), session: "Ivo", slug: "search-reindex" }),
  questionAsk(MULTI_Q, 32, { created: ago(40), session: "Cy", slug: "job-queue" }),
  questionAsk(DRAFT_Q, 33, { created: ago(6), session: "Lead" }),
];

/** Many asks for the 50+ case: the filter appears above 12 entries and the group head counts them all. */
export function manyAsks(count: number): readonly AskJson[] {
  return Array.from(
    { length: count },
    (_, at): AskJson => ({
      call: null,
      created: ago(10 + (at * HOUR) / MINUTE / 4),
      html: at % 3 === 0 ? ROLLOUT : KEEP,
      id: 100 + at,
      session: ["Ann", "Bob", "Cy", "Dee", "Ivo"][at % 5] ?? "Ann",
      slug: `ticket-${at % 9}`,
      urgent: null,
    }),
  );
}

/** The question `GO_ASK` holds, as `GET /api/lenses/release-13-2` answers it. */
export const GO_READ = questionLens(GO_Q, GO_ASK.id);
