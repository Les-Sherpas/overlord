/** Asks and approvals waiting on the owner, for the Questions stories. */
import type { AskJson, NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { GRAPH_PNG } from "./graphPng";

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

export const LENS_ASK: AskJson = {
  call: "tasks-panel",
  lens: {
    actions: [
      { danger: false, default: true, id: "install", label: "Install" },
      { danger: false, default: false, id: "revise", label: "Revise" },
      { danger: true, default: false, id: "drop", label: "Drop it" },
    ],
    id: "tasks-panel",
    title: "Install the Tasks panel v2?",
  },
  created: ago(12),
  html: "",
  id: 5,
  session: "Lead",
  slug: null,
  urgent: null,
};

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
  { ...LENS_ASK, id: 25, session: "Bob", slug: "billing-v2" },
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

/** A lens as `GET /api/lenses/<id>` answers it, with its open ask on row `row`. */
function lensRead(id: string, title: string, row: number, html: string) {
  return {
    actions: LENS_ASK.lens?.actions ?? [],
    ask: { choice: null, id, note: null, row, state: "open" },
    html,
    id,
    placement: "chat",
    script: null,
    session: "Lead",
    set_by: "Lead",
    set_ts: 1,
    created_ts: 1,
    template: null,
    title,
  } as const;
}

/** An ask on lens `id`, as the snapshot carries it. */
function lensAsk(id: string, title: string, row: number): AskJson {
  return { ...LENS_ASK, id: row, lens: { actions: LENS_ASK.lens?.actions ?? [], id, title } };
}

/** The lens of Loup's report: one paragraph and one wide screenshot, the body the reader must give its room to. */
export const SHOT_ASK = lensAsk("tasks-graph", "Tasks graph B2", 26);
export const SHOT_READ = lensRead(
  "tasks-graph",
  "Tasks graph B2",
  26,
  `<p>The B2 layout: each task a box, its slot's order left to right, what waits on what below. Install it in the Tasks panel?</p><img class="ov-media" alt="Tasks graph B2" src="${GRAPH_PNG}">`,
);

/** Two screenshots one under the other. */
export const SHOTS_ASK = lensAsk("tasks-graphs", "B1 or B2?", 27);
export const SHOTS_READ = lensRead(
  "tasks-graphs",
  "B1 or B2?",
  27,
  `<p>B1 on top, B2 under it.</p><img class="ov-media" alt="B1" src="${GRAPH_PNG}"><img class="ov-media" alt="B2" src="${GRAPH_PNG}">`,
);

/** A long lens: a 24-row table, taller than any reader. */
export const LONG_ASK = lensAsk("slot-table", "Requeue these 24 slots?", 28);
export const LONG_READ = lensRead(
  "slot-table",
  "Requeue these 24 slots?",
  28,
  `<p>Every slot that expired overnight, oldest first.</p><table><tr><th>Slot</th><th>Task</th><th>Waited</th></tr>${Array.from(
    { length: 24 },
    (_, at) => `<tr><td>#${800 + at}</td><td>ticket-${at}</td><td>${at + 2} h</td></tr>`,
  ).join("")}</table>`,
);

/** A one-line lens. */
export const TINY_ASK = lensAsk("one-line", "Restart overlordd?", 29);
export const TINY_READ = lensRead(
  "one-line",
  "Restart overlordd?",
  29,
  "<p>It restarts in 2 s.</p>",
);

/**
 * A lens whose content grows after it is drawn, as a refresh script's new HTML or a late image does: a second
 * paragraph appears 800 ms in.
 */
export const GROWING_ASK = lensAsk("growing", "Deploy log", 30);
export const GROWING_READ = lensRead(
  "growing",
  "Deploy log",
  30,
  `<p>Waiting for the log…</p><div id="more"></div><script>setTimeout(()=>{document.getElementById("more").innerHTML="${Array.from(
    { length: 12 },
    (_, at) => `<p>step ${at + 1}: done</p>`,
  ).join("")}"},800)</script>`,
);

/** The lens `LENS_ASK` holds, as `GET /api/lenses/tasks-panel` answers it: its HTML and its open ask. */
export const LENS_READ = {
  actions: LENS_ASK.lens?.actions ?? [],
  ask: { choice: null, id: "tasks-panel", note: null, row: LENS_ASK.id, state: "open" },
  html: "<h3>Tasks panel v2</h3><p>One row per open task: its title, its slot and what it waits on, the oldest first.</p><table><tr><th>Task</th><th>Waits on</th></tr><tr><td>apt-timeout</td><td>review</td></tr><tr><td>card-body-theme</td><td>CI</td></tr></table>",
  id: "tasks-panel",
  placement: "chat",
  script: null,
  session: "Lead",
  set_by: "Lead",
  set_ts: 1,
  created_ts: 1,
  template: null,
  title: "Install the Tasks panel v2?",
} as const;
