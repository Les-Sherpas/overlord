/**
 * An invented workspace's roles and prompt parts, as `/api/roles`, `/api/parts` and `/api/parts/{id}` answer them, for
 * the Settings → Roles tests and stories. Every name, session and text here is made up.
 */
import type {
  BlastRadiusV1,
  GeneratedLayerV1,
  IncludeV1,
  PartKindV1,
  PartScopeV1,
  PartSummaryV1,
  PartV1,
  Profile,
  RevisionsV1,
  RevisionV1,
  RoleModelV1,
  RoleV1,
  RuleV1,
} from "../client/types.gen";

type PartSeed = {
  readonly id: string;
  readonly title: string;
  readonly scope: PartScopeV1;
  readonly kind: PartKindV1;
  readonly role: Profile | null;
};

const SEEDS: readonly PartSeed[] = [
  { id: "common", kind: "ruled", role: null, scope: "shared", title: "Common prompt" },
  { id: "merge", kind: "ruled", role: null, scope: "shared", title: "Merge procedure" },
  { id: "peers", kind: "ruled", role: null, scope: "shared", title: "Peers" },
  { id: "delivery-basics", kind: "ruled", role: null, scope: "shared", title: "Delivery basics" },
  { id: "delegate-to-omp", kind: "ruled", role: null, scope: "shared", title: "Delegate to omp" },
  { id: "lead-system", kind: "ruled", role: "lead", scope: "local", title: "Lead System" },
  {
    id: "lead-personality",
    kind: "prose",
    role: "lead",
    scope: "local",
    title: "Lead Personality",
  },
  { id: "worker", kind: "ruled", role: "worker", scope: "local", title: "Worker" },
  {
    id: "documentalist",
    kind: "ruled",
    role: "documentalist",
    scope: "local",
    title: "Documentalist",
  },
  { id: "reviewer", kind: "ruled", role: "reviewer", scope: "local", title: "Reviewer" },
  {
    id: "orchestrator",
    kind: "ruled",
    role: "orchestrator",
    scope: "local",
    title: "Orchestrator",
  },
  { id: "sweeper", kind: "ruled", role: "sweeper", scope: "local", title: "Sweeper" },
];

/** Each role's stack in the order `shipped_stack` (crates/overlord/src/swarm/stack.rs) ships it. */
const STACKS: Readonly<Record<Profile, readonly string[]>> = {
  documentalist: ["common", "peers", "documentalist"],
  lead: ["common", "delegate-to-omp", "lead-system", "lead-personality"],
  orchestrator: ["common", "merge", "peers", "delivery-basics", "orchestrator"],
  reviewer: ["common", "merge", "peers", "delivery-basics", "reviewer"],
  sweeper: ["common", "merge", "peers", "sweeper"],
  worker: ["common", "merge", "peers", "delivery-basics", "delegate-to-omp", "worker"],
};

const WORDS: Readonly<Record<Profile, string>> = {
  documentalist: "documentalist",
  lead: "main session",
  orchestrator: "orchestrator",
  reviewer: "reviewer",
  sweeper: "sweeper",
  worker: "worker",
};

const SESSIONS: Readonly<Record<Profile, readonly string[]>> = {
  documentalist: ["Dora"],
  lead: ["Ada"],
  orchestrator: ["Otto"],
  reviewer: ["Rex-1", "Rex-2"],
  sweeper: [],
  worker: ["Ann", "Bob", "Cy"],
};

const PROFILES: readonly Profile[] = [
  "lead",
  "worker",
  "documentalist",
  "reviewer",
  "orchestrator",
  "sweeper",
];

const rule = (o: Partial<RuleV1> & Pick<RuleV1, "id" | "part" | "template">): RuleV1 => ({
  active: true,
  baseMoved: false,
  edited: false,
  examples: [],
  generated: null,
  origin: "repo",
  place: { at: "shipped" },
  repoTemplate: o.template,
  text: o.template,
  when: "always",
  ...o,
});

/** The rules of each ruled part, in reading order. */
const RULES: Readonly<Record<string, readonly RuleV1[]>> = {
  common: [
    rule({
      id: "session",
      part: "common",
      template:
        "You are {{ W }}, a session of workspace {{ WORKSPACE }}. The main session is {{ MAIN }}.",
    }),
    rule({
      examples: [
        { kind: "pass", text: "Calls the voice tool before drafting a reply as the user." },
      ],
      id: "voice",
      part: "common",
      template: "Before you speak for the user, read their voice and follow it.",
    }),
  ],
  merge: [
    rule({
      id: "slot-roles",
      part: "merge",
      template: "The session that opens a pull request orders its slot.",
    }),
    rule({
      id: "slot-order",
      part: "merge",
      template: "Order a slot as soon as you know a pull request will open.",
    }),
    rule({
      id: "slot-ready",
      part: "merge",
      template: "Mark the slot ready once the gate is green on its head.",
    }),
  ],
  peers: [
    rule({
      generated: "peers",
      id: "peers",
      part: "peers",
      template: "{{ PEERS_START }}",
      text: "Your overlord verbs are your MCP tools; message another session with `write` to its agent URI.",
    }),
  ],
  "delivery-basics": [
    rule({
      id: "gate",
      part: "delivery-basics",
      template: "Your gate is local, green on the head you push.",
    }),
    rule({
      id: "pr-titles",
      part: "delivery-basics",
      template: "A pull request is titled as a Conventional Commit header.",
    }),
    rule({
      id: "speed-over-history",
      part: "delivery-basics",
      template: "Quality is in the code, not in the history.",
    }),
  ],
  "delegate-to-omp": [
    rule({
      id: "delegate-to-omp",
      part: "delegate-to-omp",
      template: "Anything omp already does, Overlord delegates to omp.",
    }),
  ],
  worker: [
    rule({
      examples: [
        { kind: "pass", text: "The spec leaves the retry count open: pick 3 and note why." },
        { kind: "fail", text: "Asking the user whether 3 or 5 retries is better." },
      ],
      id: "ask",
      part: "worker",
      template: "Never ask the user anything: decide every reversible choice yourself and note it.",
    }),
    rule({
      edited: true,
      id: "ticket",
      part: "worker",
      repoTemplate: "Do your task fully.",
      template: "Do your task fully, and keep its notes current.",
    }),
    rule({
      active: false,
      id: "follow-ups",
      part: "worker",
      template: "A follow-up is a new task, asked from the main session.",
    }),
    rule({
      id: "red-ci",
      origin: "workspace",
      part: "worker",
      repoTemplate: null,
      template: "A red check on your head is yours to chase before anything else.",
    }),
  ],
};

function genericRules(id: string): readonly RuleV1[] {
  return [
    rule({ id: `${id}-first`, part: id, template: `The first rule of the ${id} part.` }),
    rule({ id: `${id}-second`, part: id, template: `The second rule of the ${id} part.` }),
  ];
}

function rulesOf(seed: PartSeed): readonly RuleV1[] {
  return seed.kind === "prose" ? [] : (RULES[seed.id] ?? genericRules(seed.id));
}

const readersOf = (id: string): Profile[] => PROFILES.filter((p) => STACKS[p].includes(id));

function summaryOf(seed: PartSeed): PartSummaryV1 {
  const rules = rulesOf(seed);
  return {
    baseMoved: false,
    counts: {
      active: rules.filter((r) => r.active).length,
      generated: rules.filter((r) => r.generated !== null).length,
      off: rules.filter((r) => !r.active).length,
      total: rules.length,
      withExamplePair: rules.filter(
        (r) =>
          r.examples.some((e) => e.kind === "pass") && r.examples.some((e) => e.kind === "fail"),
      ).length,
      workspace: rules.filter((r) => r.origin === "workspace").length,
    },
    edited: rules.some((r) => r.edited),
    forkedFrom: null,
    id: seed.id,
    kind: seed.kind,
    lines: seed.kind === "prose" ? 4 : rules.length,
    owner: "repo",
    revision: rules.some((r) => r.edited) ? 3 : 0,
    role: seed.role,
    scope: seed.scope,
    title: seed.title,
    usedBy: readersOf(seed.id).map((role) => ({
      disabledRules: [],
      position: STACKS[role].indexOf(seed.id) + 1,
      role,
    })),
  };
}

const block = (template: string): PartV1["body"] => ({
  baseMoved: false,
  edited: false,
  repoTemplate: template,
  template,
  text: template,
});

/** Every part, the shipped ones in Settings' order. */
export const PARTS: readonly PartSummaryV1[] = SEEDS.map(summaryOf);

/** Each part's text, by id: what `GET /api/parts/{id}` answers. */
export const PART_TEXTS: Readonly<Record<string, PartV1>> = Object.fromEntries(
  SEEDS.map((seed) => [
    seed.id,
    {
      body:
        seed.kind === "prose"
          ? block(
              "Speak plainly and briefly.\nLead with the answer.\nNo flattery.\nAsk nothing you can find.",
            )
          : null,
      footer:
        seed.kind === "ruled"
          ? block(seed.id === "worker" ? "A task reaches you as a prompt: start it." : "")
          : null,
      header: seed.kind === "ruled" ? block("") : null,
      part: summaryOf(seed),
      rules: [...rulesOf(seed)],
    } satisfies PartV1,
  ]),
);

/** A save of the worker part at `rev`, with its rules as `rules` holds them. */
function workerRevision(
  rev: number,
  by: string,
  note: string | null,
  rules: readonly RuleV1[],
): RevisionV1 {
  return {
    body: null,
    by,
    footer: "A task reaches you as a prompt: start it.",
    header: "",
    note,
    rev,
    rules: [...rules],
    source: "",
    ts: 1_796_000_000 + rev * 3_600,
  };
}

const WORKER_NOW = RULES.worker as readonly RuleV1[];

/** The worker's rules now, with rule `ticket` reading `template` (its shipped text, unedited, when null). */
function withTicket(template: string | null): RuleV1[] {
  return WORKER_NOW.map((r) =>
    r.id === "ticket"
      ? { ...r, edited: template !== null, template: template ?? r.repoTemplate ?? r.template }
      : r,
  );
}

const followUpsOn = (rules: readonly RuleV1[]) =>
  rules.map((r) => (r.id === "follow-ups" ? { ...r, active: true } : r));

/**
 * The worker part's saves, oldest first, as `GET /api/parts/worker/revisions` answers them: the migration carried the
 * workspace's rule `red-ci` over, then `ticket` was edited, then edited again with `follow-ups` switched off, which is
 * the text now.
 */
export const WORKER_REVISIONS: RevisionsV1 = {
  part: "worker",
  revisions: [
    workerRevision(
      1,
      "migration",
      "carried over from the earlier rules",
      followUpsOn(withTicket(null)),
    ),
    workerRevision(
      2,
      "user",
      "Notes are part of the task",
      followUpsOn(withTicket("Do your task fully, and keep notes.")),
    ),
    workerRevision(3, "user", null, WORKER_NOW),
  ],
};

function include(id: string, role: Profile): IncludeV1 {
  const seed = SEEDS.find((s) => s.id === id) as PartSeed;
  return {
    disabledRules: [],
    kind: seed.kind,
    part: id,
    position: STACKS[role].indexOf(id) + 1,
    scope: seed.scope,
    state: "present",
    title: seed.title,
    usedBy: readersOf(id).length,
  };
}

/** Overlord's texts a role reads, in reading order: its MCP instructions and tools, the fixed section, the peers rule. */
function generatedOf(role: Profile): GeneratedLayerV1[] {
  return [
    { at: { at: "beforeStack" }, size: 6, what: "mcpInstructions" },
    { at: { at: "beforeStack" }, size: role === "lead" ? 41 : 24, what: "tools" },
    { at: { at: "first" }, size: 7, what: "fixed" },
    ...(STACKS[role].includes("peers")
      ? [{ at: { at: "rule", part: "peers", rule: "peers" }, size: 3, what: "peers" } as const]
      : []),
  ];
}

/**
 * Each role's model and effort: the main session on Claude Opus 5.5 at medium, the reviewers on their own model at
 * high, the sweeper on its cheap default, every other role following the main session's.
 */
const MODELS: Readonly<Record<Profile, RoleModelV1>> = {
  documentalist: { effort: null, model: null, startsOn: "mimic/claude-opus-5-5:medium" },
  lead: {
    effort: "medium",
    model: "mimic/claude-opus-5-5",
    startsOn: "mimic/claude-opus-5-5:medium",
  },
  orchestrator: { effort: null, model: null, startsOn: "mimic/claude-opus-5-5:medium" },
  reviewer: {
    effort: "high",
    model: "mimic/claude-sonnet-5-5",
    startsOn: "mimic/claude-sonnet-5-5:high",
  },
  sweeper: {
    effort: null,
    model: "mimic/claude-haiku-5-5",
    startsOn: "mimic/claude-haiku-5-5:medium",
  },
  worker: { effort: null, model: null, startsOn: "mimic/claude-opus-5-5:medium" },
};

/** Every role with its stack, sessions and model: what `GET /api/roles` answers. */
export const ROLES: { readonly roles: readonly RoleV1[] } = {
  roles: PROFILES.map((role) => ({
    generated: generatedOf(role),
    icon: "",
    liveSessions: [...SESSIONS[role]],
    model: MODELS[role],
    promptError: null,
    revision: 0,
    role,
    shippedStackMoved: false,
    stack: STACKS[role].map((id) => include(id, role)),
    stackEdited: false,
    word: WORDS[role],
  })),
};

/**
 * `ROLES` with the worker's stack naming, third, a part the workspace no longer has (`retired-part`, a shipped part a
 * release renamed), and switching rule `slot-ready` of its merge procedure off.
 */
export const ROLES_WITH_MISSING_PART: { readonly roles: readonly RoleV1[] } = {
  roles: ROLES.roles.map((r) => {
    if (r.role !== "worker") {
      return r;
    }
    const stack = r.stack.map((i) =>
      i.part === "merge" ? { ...i, disabledRules: ["slot-ready"] } : i,
    );
    return {
      ...r,
      generated: r.generated.filter((g) => g.at.at === "beforeStack"),
      promptError:
        "no part `retired-part` in /test/workspace: the parts are the shipped prompts and the ones the workspace made",
      stack: [
        ...stack.slice(0, 2),
        { disabledRules: [], part: "retired-part", position: 3, state: "missing" as const },
        ...stack.slice(2).map((i) => ({ ...i, position: i.position + 1 })),
      ],
      stackEdited: true,
    };
  }),
};

/** What an edit of `part` reaches: every role reading it, their sessions, the rule `changed` and a one-line diff. */
export function blastOf(part: string, changed: string): BlastRadiusV1 {
  const roles = readersOf(part);
  const sessions = roles.flatMap((r) => SESSIONS[r]);
  return {
    confirm: { revision: PARTS.find((p) => p.id === part)?.revision ?? 0, roles },
    problems: [],
    roles: roles.map((role) => ({
      role,
      ruleDiff: { added: [], changed: [changed], removed: [] },
      textDiff: `@@ -1 +1 @@\n-<rule id="${changed}"> the old text\n+<rule id="${changed}"> the new text`,
    })),
    sessions: {
      nextDispatch: sessions.slice(2),
      nextStart: sessions,
      paneGone: [],
      toldNow: sessions.slice(0, 2),
    },
  };
}
