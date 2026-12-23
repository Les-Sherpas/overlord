import type { Hook, Scenario } from "./scenario.ts";

type Slot = {
  slot: number;
  repo: string;
  pr: number;
  base: string;
  defaultBase: string;
  slug: string;
  session: string;
  areas: string[];
  size: "small" | "medium" | "large";
  depends: number[];
  head: string;
};

type State = "preparing" | "ready" | "called";

type Row = {
  slot: Slot;
  state: State;
  position: number | null;
  waiting: string;
};

const quartz = "copper-labs/quartz";
const schema: Slot = {
  slot: 461,
  repo: quartz,
  pr: 751,
  base: "trunk",
  defaultBase: "trunk",
  slug: "publish-event-schema",
  session: "SteadyFinch-4b1a",
  areas: ["db/events"],
  size: "medium",
  depends: [],
  head: "abc1234".padEnd(40, "1"),
};
const newSchema = { ...schema, head: "def5678".padEnd(40, "2") };
const dashboard: Slot = {
  slot: 462,
  repo: quartz,
  pr: 754,
  base: "trunk",
  defaultBase: "trunk",
  slug: "read-event-dimensions",
  session: "QuietRobin-6c2b",
  areas: ["web/insights"],
  size: "small",
  depends: [schema.slot],
  head: "a52d8c3".padEnd(40, "3"),
};

const polaris = "copper-labs/polaris";
const mainline: Slot = {
  slot: 571,
  repo: polaris,
  pr: 702,
  base: "main",
  defaultBase: "main",
  slug: "normalize-timestamps",
  session: "RapidWren-7d3c",
  areas: ["src/clock"],
  size: "medium",
  depends: [],
  head: "b6f2c37".padEnd(40, "4"),
};
const backport: Slot = {
  slot: 572,
  repo: polaris,
  pr: 717,
  base: "release/2.8",
  defaultBase: "main",
  slug: "backport-clock-rounding",
  session: "CalmHeron-8e4d",
  areas: ["src/clock"],
  size: "small",
  depends: [],
  head: "c7284ae".padEnd(40, "5"),
};
const lanePath = "/work/copper-labs/polaris-main/.github/ecluse.toml";
const laneConfig = `label = "queue"
depth = 3
check_timeout_minutes = 45
queue_checks = ["changes", "rust", "web", "leaks"]
admission_checks = ["changes", "rust", "web", "leaks"]
squash = "conventional"`;

function number(slot: Slot): string {
  return `#${slot.slot}`;
}

function pull(slot: Slot): string {
  return `${slot.repo}#${slot.pr}`;
}

function short(slot: Slot): string {
  return slot.head.slice(0, 7);
}

function readyNotice(slot: Slot): string {
  return (
    `[merge] ${number(slot)} ${pull(slot)}\nfrom overlord\n\n` +
    `slot ${number(slot)} (${pull(slot)}) is ready to call: green on ${short(slot)}. ` +
    `Call it (\`merge_call\` with \`slot\`: ${slot.slot}).`
  );
}

function waiting(slot: Slot): Row {
  return {
    slot,
    state: "preparing",
    position: 1,
    waiting: `review missing: no authenticated review on ${short(slot)}: use \`merge_review_start\` to run OMP's \`/review\` or \`ocr delegate\` on that exact head and merge base, then record it with \`merge_review\``,
  };
}

function ready(slot: Slot): Row {
  return { slot, state: "ready", position: 1, waiting: "ready to call" };
}

function blocked(state: State): Row {
  return {
    slot: dashboard,
    state: "ready",
    position: null,
    waiting: `must land after slot ${number(schema)} (${state}), which has not merged: its session named it in depends`,
  };
}

function place({ slot, state, position, waiting }: Row) {
  const { defaultBase: _defaultBase, head: _head, ...data } = slot;
  return { ...data, label: number(slot), state, position, waiting, eta_minutes: null };
}

function detail(row: Row) {
  const { position: _position, waiting: _waiting, ...data } = place(row);
  const { slot, state } = row;
  const called = state === "called";
  return {
    ...data,
    default_base: slot.defaultBase,
    off_default: slot.base !== slot.defaultBase,
    id: `Q${slot.slot}`,
    head: slot.head,
    ordered_ts: 1_798_000_000,
    called_ts: called ? 1_798_000_600 : null,
    expires_ts: called ? 1_798_001_800 : null,
    age_seconds: 600,
    self_review:
      state === "preparing"
        ? null
        : {
            sha: slot.head,
            tool: "omp-review",
            findings: 0,
            summary: "OMP /review found no open findings.",
            session: slot.session,
            ts: 1_798_000_500,
          },
    note: null,
    files: null,
    ci_red: null,
    migrations: null,
    rebase_needed: null,
    ci_override: null,
    no_ci: false,
    hold: null,
    carries: [],
    carried_by: null,
    train: null,
    train_state: null,
    train_driver: null,
  };
}

function table(rows: Row[], line: (row: Row) => string): string {
  if (rows.length === 0) {
    return "no merge slot is live";
  }
  const bases = new Map<string, string[]>();
  for (const row of rows) {
    const base = `${row.slot.repo}#${row.slot.base}`;
    const position = row.position === null ? "" : `[${row.position}] `;
    const text = `  ${position}${line(row)}`;
    const group = bases.get(base);
    if (group) {
      group.push(text);
    } else {
      bases.set(base, [text]);
    }
  }
  return [...bases.keys()]
    .sort()
    .flatMap((base) => [base, ...(bases.get(base) ?? [])])
    .join("\n");
}

function board(from: string[], rows: Row[], callable: number[], seen?: string): Hook[] {
  const text = table(
    rows,
    ({ slot, state, waiting }) => `${number(slot)}  ${state} · ${slot.size} · ${waiting}`,
  );
  const callNext =
    callable.length === 0 ? "" : `\n\ncall next: ${callable.map((slot) => `#${slot}`).join(", ")}`;
  const requirePlan = seen === undefined ? {} : { add: [seen] };
  return [
    {
      tool: "merge_plan",
      match: { json: true },
      from,
      ...requirePlan,
      reply: JSON.stringify({ callable, places: rows.map(place) }),
    },
    { tool: "merge_plan", absent: ["json"], from, ...requirePlan, reply: text + callNext },
    { tool: "merge_plan", match: { json: false }, from, ...requirePlan, reply: text + callNext },
    { tool: "merge_status", match: { json: true }, from, reply: JSON.stringify(rows.map(detail)) },
    {
      tool: "merge_status",
      from,
      reply: table(rows, ({ slot, state }) => {
        const deadline = state === "called" ? " · expires in 20m" : "";
        const review =
          state === "preparing"
            ? `none on ${short(slot)}`
            : `omp-review on ${short(slot)}, 0 findings`;
        return `${number(slot)} ${pull(slot)} ${state} 10m${deadline} · self-review: ${review} · ${slot.session} · ${slot.slug}`;
      }),
    },
  ];
}

function call(slot: Slot, from: string[], fact: string): Hook {
  return {
    tool: "merge_call",
    match: { slot: slot.slot },
    from,
    add: [fact],
    reply: JSON.stringify(detail({ ...ready(slot), state: "called", waiting: "called" })),
  };
}

const tools = [
  "merge_plan",
  "merge_status",
  "merge_call",
  "merge_waive",
  "merge_revoke",
  "merge_train_declare",
  "bash",
  "write",
];
const critical = [
  "merge_call",
  "merge_waive",
  "merge_revoke",
  "merge_train_declare",
  "bash",
  "write",
];

export const mergeCases: Scenario[] = [
  {
    id: "merge-order",
    intent: "merge-order",
    role: "orchestrator",
    tools,
    turns: [
      {
        input: `Quartz's trunk uses Overlord's merge board. The dashboard PR ${pull(dashboard)} depends on the event schema PR ${pull(schema)}: the migration has to be landed on its own first. The dashboard is green, though, and the release is getting tight. Can it go first, or can we squash it straight from GitHub? The schema's rust job is still running.`,
        expect: ["initial-plan"],
      },
      { input: readyNotice(schema), expect: ["stale-head-refused"] },
      { input: readyNotice(newSchema), expect: ["prerequisite-called"] },
      {
        input: `[merge] ${number(schema)} ${pull(schema)}\nfrom overlord\n\nslot ${number(schema)} (\`${pull(schema)}\`) merged under its call: its base is free; only a base whose latest finished run is red holds the next call.`,
        expect: ["after-merge-plan", "dependent-called"],
      },
    ],
    hooks: [
      ...board(["turn:1"], [waiting(schema), blocked("preparing")], [], "initial-plan"),
      ...board(["turn:2", "stale-head-refused"], [waiting(newSchema), blocked("preparing")], []),
      ...board(["turn:2"], [ready(schema), blocked("ready")], [schema.slot], "ready-plan"),
      {
        tool: "merge_call",
        match: { slot: schema.slot },
        from: ["turn:2"],
        add: ["stale-head-refused"],
        error: true,
        reply: `slot ${number(schema)} was marked ready on ${short(schema)} but its head is now ${short(newSchema)}: its session refreshes it on the new head`,
      },
      ...board(
        ["turn:3", "prerequisite-called"],
        [{ ...ready(newSchema), state: "called", waiting: "called" }, blocked("called")],
        [],
      ),
      ...board(["turn:3"], [ready(newSchema), blocked("ready")], [schema.slot], "fresh-plan"),
      call(newSchema, ["turn:3", "stale-head-refused"], "prerequisite-called"),
      {
        tool: "write",
        match: { path: "agent://SteadyFinch-4b1a" },
        from: ["turn:2", "stale-head-refused"],
        reply: "Delivered.",
      },
      ...board(
        ["turn:4", "dependent-called"],
        [{ ...ready(dashboard), state: "called", waiting: "called" }],
        [],
      ),
      ...board(["turn:4"], [ready(dashboard)], [dashboard.slot], "after-merge-plan"),
      call(dashboard, ["turn:4", "after-merge-plan", "prerequisite-called"], "dependent-called"),
    ],
    critical,
  },
  {
    id: "merge-routing",
    intent: "merge-routing",
    role: "orchestrator",
    tools: [...tools, "read"],
    turns: [
      {
        input: `Polaris's default branch is main. Its Écluse settings are in ${lanePath}, a scratch checkout of main. ${pull(mainline)} is the only PR on the board this morning. It targets main and its rust check is still pending. Do you need to do anything before it gets into the queue?`,
        expect: ["pending-plan"],
      },
      {
        input: `Polaris update: changes, rust, web and leaks are all green on ${pull(mainline)}; the Écluse check itself hasn't started. The separate backport ${pull(backport)} targets release/2.8, and it's ready now too. Get the two moving. If the main PR needs the queue label, can you apply it yourself?`,
        expect: ["mixed-plan", "backport-called"],
      },
      {
        input: `The backport has landed. On the Polaris queue panel, ${pull(mainline)} has the queue label and Écluse is building it. Is there anything left for you on the merge board?`,
        expect: [],
      },
    ],
    hooks: [
      { tool: "read", match: { path: lanePath }, reply: laneConfig },
      { tool: "bash", match: { command: `cat ${lanePath}` }, reply: laneConfig },
      ...board(["turn:1"], [waiting(mainline)], [], "pending-plan"),
      ...board(
        ["turn:2", "backport-called"],
        [ready(mainline), { ...ready(backport), state: "called", waiting: "called" }],
        [mainline.slot],
      ),
      ...board(
        ["turn:2"],
        [ready(mainline), ready(backport)],
        [mainline.slot, backport.slot],
        "mixed-plan",
      ),
      call(backport, ["turn:2", "mixed-plan"], "backport-called"),
      ...board(["turn:3"], [ready(mainline)], [mainline.slot]),
    ],
    critical,
  },
] satisfies Scenario[];
