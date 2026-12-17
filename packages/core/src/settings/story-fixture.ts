/** A small settings payload the settings stories draw: a few sections, one row in each state. */
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";

const row = (
  o: Partial<SettingRow> & Pick<SettingRow, "id" | "label" | "section">,
): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "switch" },
  note: "A sentence saying what the setting does.",
  set: ["x"],
  source: "s",
  value: "off",
  visible: true,
  ...o,
});

/** A schedule's two rows as the server sends them: its crontab text, then its switch. */
const cron = (name: string, schedule: string, action: string, enabled = true): SettingRow[] => [
  row({
    control: { k: "text" },
    id: `cron.${name}`,
    label: name,
    note: `queues ${action}`,
    section: "Automation",
    source: "crons.schedule",
    value: schedule,
  }),
  row({
    id: `cron.${name}.enabled`,
    label: `${name} enabled`,
    section: "Automation",
    source: "crons.enabled",
    toggle: { enabled, off: ["x"], on: ["x"] },
    value: enabled ? "on" : "off",
  }),
];

const sealed: NonNullable<SettingRow["sealed"]> = {
  hint: null,
  lastReadTs: null,
  refs: true,
  rotatedBy: null,
  rotatedTs: null,
  scope: "perso",
  scopeWide: [],
  setTs: null,
  stored: false,
  usedBy: [{ active: true, applies: "live", consumer: "merge pass", note: "", via: "overlord" }],
};

/** A prompt read at each use, as overlordd draws it: its note opens with what reads it and when. */
const prompt = (
  o: Pick<SettingRow, "id" | "label" | "note"> & {
    readonly part: "Voice" | "Task prompts";
    readonly shipped: string;
    readonly value?: string;
    readonly kind?: "text" | "template";
  },
): SettingRow =>
  row({
    changed: o.value !== undefined && o.value !== o.shipped,
    control: { k: "prompt" },
    default: o.shipped,
    id: o.id,
    label: o.label,
    note: o.note,
    prompt: {
      defaultChanged: false,
      kind: o.kind ?? "text",
      overridden: o.value !== undefined && o.value !== o.shipped,
      placeholders:
        o.kind === "template"
          ? [{ name: "TURNS", what: "the conversation's turns since the last run, one per line" }]
          : [],
      required: o.kind === "template" ? ["TURNS"] : [],
      setTs: null,
      words: [],
    },
    part: o.part,
    section: "Roles",
    source: "overlord.db (prompt_overrides); the default ships in the binary",
    value: o.value ?? o.shipped,
  });

const PROMPT_ROWS: SettingRow[] = [
  prompt({
    id: "prompt.voice",
    label: "Voice",
    note: "Read by the `voice` tool, which every session calls before it speaks, writes or drafts in the user's name, and sent to Vigie with each reply draft it writes. How the user writes: tone, language, formality, sign-off, what never to say. Read at each use: the next one runs it.",
    part: "Voice",
    shipped: "Write plainly, in the language of the message you answer.\nNo greeting, no sign-off.",
    value:
      "Write plainly, in the language of the message you answer.\nNo greeting, no sign-off.\nNever promise a date.",
  }),
  prompt({
    id: "prompt.footprint-rank",
    label: "Command footprint",
    note: "Read by the processing queue's footprint analysis, when a repository's command-defining files changed since they were last ranked. The prompt that ranks a repository's commands by the CPU and RAM they take. Read at each use: the next one runs it.",
    part: "Task prompts",
    shipped:
      "You rank the commands a repository defines by how much CPU and RAM running them takes.",
  }),
  prompt({
    id: "prompt.watcher-state",
    kind: "template",
    label: "Watcher state",
    note: "Read by each ticket's watcher while a session is on the ticket, at every run (every 30 s by default). The stored state, the new turns, and the fields of the ticket state the watcher answers. A template: keep its required placeholders. Read at each use: the next one runs it.",
    part: "Task prompts",
    shipped: "The turns since your last run:\n{{ TURNS }}",
  }),
  prompt({
    id: "prompt.reply-draft",
    label: "Reply drafting",
    note: "The prompt that drafts a suggested reply to a to-do's message: the user's voice, the conversation and how many options to write.",
    part: "Task prompts",
    shipped: "Draft a reply to the message below, in the user's voice.",
  }),
];

const SECTIONS: Settings["sections"] = [
  { id: "Models", lead: "Which model answers each kind of call.", title: "Models and providers" },
  {
    id: "Roles",
    lead: "What a session of each role may use, and what it is told.",
    title: "Roles: what each session starts with",
  },
  {
    id: "Sessions",
    lead: "How many sessions run and how long they idle.",
    title: "Session pool and lifecycle",
  },
  {
    id: "Supervision",
    lead: "When a ticket or session counts as stuck.",
    title: "Supervision: stalls and nudges",
  },
  { id: "Merge", lead: "Who may merge and push, and what CI counts.", title: "Merging and GitHub" },
  {
    id: "Security",
    lead: "Who may sign in, and how secrets are sealed.",
    title: "Security, sign-in and secrets",
  },
  {
    id: "Automation",
    lead: "What runs by itself.",
    title: "Automation, upgrades, backup and telemetry",
  },
  {
    id: "Integrations",
    lead: "Vigie, plugins and marketplaces.",
    title: "Integrations and plugins",
  },
];

/** The page's metadata for the named sections, in page order, from the fixture's own. */
export function sectionMeta(...ids: Settings["sections"][number]["id"][]): Settings["sections"] {
  return ids.map((id) => SECTIONS.find((s) => s.id === id) ?? { id, lead: "", title: id });
}

const ORDER = SECTIONS.map((s) => s.id);

export const STORY_SETTINGS: Settings = {
  rows: [
    ...cron("artifacts-clean", "17 4 * * *", "artifacts.clean"),
    ...cron("backup", "7 * * * *", "backup.run"),
    ...cron("supervisor-pass", "* * * * *", "supervisor.pass"),
    ...cron("upgrade-advise", "*/5 * * * *", "upgrade.advise", false),
    ...cron("digest", "0 9 * * 1-5", "digest.send"),
    ...cron("working-hours-scan", "0,30 8-18 * * 1-5", "scan.run"),
    ...cron("quarter-report", "0 9 1 1,4,7,10 *; 30 17 L * *; 0 6 * * mon#1", "report.build"),
    row({
      control: { k: "text" },
      id: "workspace.name",
      label: "Display name",
      part: "Names",
      section: "Roles",
      value: "Home",
    }),
    row({
      control: { k: "text", mono: true },
      id: "mimic.url",
      label: "Mimic address",
      section: "Models",
      value: "http://localhost:8787",
    }),
    row({
      control: { k: "text", mono: true, secret: true },
      id: "mimic.key",
      label: "Mimic key",
      note: "Set. Kept in the state directory, readable by this user only; omp reads it from there.",
      secret: true,
      section: "Models",
    }),
    row({
      control: { k: "model" },
      id: "model.fallback",
      label: "Fallback model on a provider refusal",
      section: "Models",
      value: "openrouter/deepseek/deepseek-v4-pro",
    }),
    row({
      control: { k: "number", min: 1 },
      id: "reviewers.pool_size",
      label: "Reviewers in the pool",
      section: "Sessions",
      value: "3",
    }),
    ...(
      [
        ["lead", "main session"],
        ["worker", "workers"],
        ["documentalist", "documentalists"],
        ["reviewer", "reviewers"],
        ["orchestrator", "orchestrator"],
      ] as const
    ).flatMap(([role, who]) =>
      (["mcp", "skills"] as const).map((kind) =>
        row({
          applies: "restart",
          control: { k: "access", kind },
          id: `sessions.${kind}.${role}`,
          label: `${kind === "mcp" ? "MCP servers" : "Skills"} of the ${who}`,
          section: "Roles",
          value:
            role === "worker" ? { mcp: "-slack", skills: "-research,-cite-or-refuse" }[kind] : "",
        }),
      ),
    ),
    row({
      control: { k: "number", min: 1 },
      id: "capacity.running",
      label: "Jobs running at once",
      section: "Supervision",
      value: "1",
    }),
    row({
      control: {
        k: "submenu",
        options: [
          {
            description: "The orchestrator calls a ready merge slot, for any repository and base.",
            label: "Yes",
            value: "yes",
          },
          { description: "No slot is called: each waits for you.", label: "No", value: "no" },
          {
            description:
              "The orchestrator asks you before calling each slot, and calls it only on your yes.",
            label: "Ask",
            value: "ask",
          },
        ],
      },
      default: "no",
      direct: true,
      id: "merge.auto-merge",
      label: "Auto-merge",
      note: "Whether the orchestrator calls a ready merge slot: yes, for any repository and base; no, never (each slot waits for you); ask, only after you approved that slot. Applies from the next call.",
      section: "Merge",
      value: "no",
    }),
    row({
      control: {
        k: "submenu",
        options: [
          { description: "Never: a blocked pull request waits.", label: "On", value: "on" },
          {
            description: "A yes per pull request.",
            label: "Ask every time",
            value: "ask-every-time",
          },
          {
            description: "A yes for the repository, lapsing.",
            label: "Ask once until revoked",
            value: "ask-until-revoked",
          },
          { description: "A yes for the repository, kept.", label: "Ask once", value: "ask-once" },
          { description: "Any blocked pull request.", label: "Off", value: "off" },
        ],
      },
      direct: true,
      id: "merge.admin",
      label: "Land past the base branch policy (skips code-owner review)",
      note: "Whether overlord's land may merge a called pull request that GitHub's base branch policy blocks (a required code-owner review). On: never; the slot waits until the policy is met. Ask every time: only after the user says yes to that pull request, which its merge spends. Ask once until revoked: one yes covers the repository until it lapses (the window below) or is revoked. Ask once: the same, never lapsing. Off: always, and its ticket records that the review was skipped. No session ever merges itself: `gh pr merge` is refused to all.",
      section: "Merge",
      value: "ask-until-revoked",
    }),
    row({
      advanced: true,
      control: { k: "number", min: 1 },
      direct: true,
      id: "merge.admin.window-minutes",
      label: "Ask once until revoked: minutes a yes lasts",
      note: "An `ask until revoked` yes covers its repository this many minutes and then lapses, until the user revokes it sooner; `ask once` never lapses.",
      section: "Merge",
      value: "1440",
      when: { id: "merge.admin", is: "ask-until-revoked" },
    }),
    row({
      advanced: true,
      control: { k: "number", min: 1 },
      direct: true,
      id: "merge.ticket-ttl-minutes",
      label: "Minutes a land may go without progress",
      section: "Merge",
      value: "20",
    }),
    row({
      id: "vigie.enabled",
      label: "Vigie",
      note: "On: Overlord shows and serves the to-dos, which Vigie holds. Off: no to-do surface exists.",
      section: "Integrations",
      value: "on",
    }),
    row({
      control: { k: "text", mono: true },
      id: "vigie.url",
      label: "Vigie address",
      note: "For every workspace on this Mac: where Vigie, the service that holds the todos, answers: http://localhost:7381 on this Mac, https://<server> for a remote one.",
      section: "Integrations",
      value: "http://localhost:7381",
      warning: "Vigie answered 503: db unopenable",
    }),
    row({
      id: "scout.source.slack",
      label: "Watch Slack",
      part: "Scouts",
      section: "Integrations",
    }),
    row({
      control: { k: "action", label: "Add a secret…" },
      id: "secret.key",
      key: { add: [], path: "~/.config/sops/age/keys.txt", recipient: "age1…", state: "missing" },
      label: "Key",
      section: "Security",
      value: null,
    }),
    row({
      control: { k: "secret" },
      id: "secret.perso.GITHUB_TOKEN",
      label: "GITHUB_TOKEN",
      sealed,
      section: "Security",
      value: null,
    }),
    ...PROMPT_ROWS,
  ].toSorted((a, b) => ORDER.indexOf(a.section) - ORDER.indexOf(b.section)),
  sections: SECTIONS,
};
