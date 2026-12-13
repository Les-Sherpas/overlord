/** A small settings payload the settings stories draw: a few sections, one row in each state. */
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";

const row = (
  o: Partial<SettingRow> & Pick<SettingRow, "id" | "label" | "section" | "tab">,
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
    section: "Schedules",
    source: "crons.schedule",
    tab: "automation",
    value: schedule,
  }),
  row({
    id: `cron.${name}.enabled`,
    label: `${name} enabled`,
    section: "Schedules",
    source: "crons.enabled",
    tab: "automation",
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
  o: Pick<SettingRow, "id" | "label" | "section" | "note"> & {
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
    section: o.section,
    source: "overlord.db (prompt_overrides); the default ships in the binary",
    tab: "sessions",
    value: o.value ?? o.shipped,
  });

const PROMPT_ROWS: SettingRow[] = [
  prompt({
    id: "prompt.voice",
    label: "Voice",
    note: "Read by the `voice` tool, which every session calls before it speaks, writes or drafts in the user's name, and sent to Vigie with each reply draft it writes. How the user writes: tone, language, formality, sign-off, what never to say. Read at each use: the next one runs it.",
    section: "Voice",
    shipped: "Write plainly, in the language of the message you answer.\nNo greeting, no sign-off.",
    value:
      "Write plainly, in the language of the message you answer.\nNo greeting, no sign-off.\nNever promise a date.",
  }),
  prompt({
    id: "prompt.footprint-rank",
    label: "Command footprint",
    note: "Read by the processing queue's footprint analysis, when a repository's command-defining files changed since they were last ranked. The prompt that ranks a repository's commands by the CPU and RAM they take. Read at each use: the next one runs it.",
    section: "Task prompts",
    shipped:
      "You rank the commands a repository defines by how much CPU and RAM running them takes.",
  }),
  prompt({
    id: "prompt.watcher-state",
    kind: "template",
    label: "Watcher state",
    note: "Read by each ticket's watcher while a session is on the ticket, at every run (every 30 s by default). The stored state, the new turns, and the fields of the ticket state the watcher answers. A template: keep its required placeholders. Read at each use: the next one runs it.",
    section: "Task prompts",
    shipped: "The turns since your last run:\n{{ TURNS }}",
  }),
  prompt({
    id: "prompt.reply-draft",
    label: "Reply drafting",
    note: "The prompt that drafts a suggested reply to a to-do's message: the user's voice, the conversation and how many options to write.",
    section: "Task prompts",
    shipped: "Draft a reply to the message below, in the user's voice.",
  }),
];

export const STORY_SETTINGS: Settings = {
  rows: [
    ...cron("artifacts-clean", "17 4 * * *", "artifacts.clean"),
    ...cron("backup", "7 * * * *", "backup.run"),
    ...cron("supervisor-pass", "* * * * *", "supervisor.pass"),
    ...cron("sweeper-pass", "*/5 * * * *", "sweeper.pass"),
    ...cron("upgrade-advise", "*/5 * * * *", "upgrade.advise", false),
    ...cron("digest", "0 9 * * 1-5", "digest.send"),
    ...cron("working-hours-scan", "0,30 8-18 * * 1-5", "scan.run"),
    ...cron("quarter-report", "0 9 1 1,4,7,10 *; 30 17 L * *; 0 6 * * mon#1", "report.build"),
    row({
      control: { k: "text" },
      id: "workspace.name",
      label: "Display name",
      section: "Sessions",
      tab: "sessions",
      value: "Home",
    }),
    row({
      control: { k: "text", mono: true },
      id: "mimic.url",
      label: "Mimic address",
      section: "Models",
      tab: "sessions",
      value: "http://localhost:8787",
    }),
    row({
      control: { k: "text", mono: true, secret: true },
      id: "mimic.key",
      label: "Mimic key",
      note: "Set. Kept in the state directory, readable by this user only; omp reads it from there.",
      secret: true,
      section: "Models",
      tab: "sessions",
    }),
    row({
      applies: "restart",
      changed: true,
      control: { k: "model" },
      default: "anthropic/claude-sonnet-5",
      id: "workspace.model",
      label: "Main session model, the workspace default",
      section: "Roles",
      tab: "sessions",
      value: "anthropic/claude-opus-5",
    }),
    row({
      control: { k: "model" },
      id: "model.fallback",
      label: "Fallback model on a provider refusal",
      section: "Models",
      tab: "sessions",
      value: "openrouter/deepseek/deepseek-v4-pro",
    }),
    row({
      control: { k: "number", min: 1 },
      id: "reviewers.pool_size",
      label: "Reviewers in the pool",
      section: "Sessions",
      tab: "sessions",
      value: "3",
    }),
    row({
      id: "sweeper.enabled",
      label: "Sweeper: go through Keep in mind",
      note: "On (the default): every few minutes (the `sweeper-pass` schedule) the sweeper reads the open Keep in mind notes and closes those whose end condition it verified, with its evidence on the note, then tells the main session and the sessions the note concerns. It never acts on a note waiting for your go. Off: it stops; notes stay as they are.",
      section: "Sessions",
      tab: "sessions",
      value: "on",
    }),
    row({
      control: { k: "number", min: 5 },
      id: "sweeper.recheck-minutes",
      label: "Sweeper: minutes before a note is checked again",
      note: "A note nothing changed on, and the sweeper could not close, is left alone this long before the next check.",
      section: "Sessions",
      tab: "sessions",
      value: "60",
    }),
    row({
      control: { k: "number", min: 1 },
      id: "sweeper.turn-minutes",
      label: "Sweeper: minutes a run may last",
      note: "A run still going after this long is aborted, so a stuck check never holds the next run back or costs more.",
      section: "Sessions",
      tab: "sessions",
      value: "10",
    }),
    row({
      control: { k: "model" },
      id: "sweeper.model",
      label: "Sweeper model",
      note: "The sweeper goes through Keep in mind on this model: keep it cheap, its checks are short. Empty uses the default, Claude Haiku 5.5.",
      section: "Roles",
      tab: "sessions",
      value: "mimic/claude-haiku-5-5",
    }),
    ...(
      [
        ["lead", "main session"],
        ["worker", "workers"],
        ["documentalist", "documentalists"],
        ["reviewer", "reviewers"],
        ["orchestrator", "orchestrator"],
        ["sweeper", "sweeper"],
      ] as const
    ).flatMap(([role, who]) =>
      (["mcp", "skills"] as const).map((kind) =>
        row({
          applies: "restart",
          control: { k: "access", kind },
          id: `sessions.${kind}.${role}`,
          label: `${kind === "mcp" ? "MCP servers" : "Skills"} of the ${who}`,
          section: "Roles",
          tab: "sessions",
          value:
            role === "sweeper" && kind === "mcp"
              ? "exa"
              : role === "worker"
                ? { mcp: "-slack", skills: "-research,-cite-or-refuse" }[kind]
                : "",
        }),
      ),
    ),
    row({
      control: { k: "number", min: 1 },
      id: "capacity.running",
      label: "Jobs running at once",
      section: "Capacity",
      tab: "sessions",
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
      tab: "merge",
      value: "no",
    }),
    row({
      control: {
        k: "submenu",
        options: [
          { description: "Never `--admin`.", label: "On", value: "on" },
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
          { description: "Any pull request.", label: "Off", value: "off" },
        ],
      },
      direct: true,
      id: "merge.admin",
      label: "`gh pr merge --admin` (skips code-owner review)",
      note: "On: refused, always. Ask every time: refused until the user says yes to that pull request, which spends the yes. Ask once until revoked: one yes covers the repository until it lapses (the window below) or is revoked. Ask once: the same, never lapsing. Off: any pull request merges with `--admin`, and its ticket records that the review was skipped.",
      section: "Merge",
      tab: "merge",
      value: "ask-until-revoked",
    }),
    row({
      control: { k: "number", min: 1 },
      direct: true,
      id: "merge.admin.window-minutes",
      label: "Ask once until revoked: minutes a yes lasts",
      note: "An `ask until revoked` yes covers its repository this many minutes and then lapses, until the user revokes it sooner; `ask once` never lapses.",
      section: "Merge",
      tab: "merge",
      value: "1440",
      when: { id: "merge.admin", is: "ask-until-revoked" },
    }),
    row({
      control: { k: "number", min: 1 },
      direct: true,
      id: "merge.ticket-ttl-minutes",
      label: "Minutes a merge call lasts",
      section: "Merge",
      tab: "merge",
      value: "45",
    }),
    row({
      id: "vigie.enabled",
      label: "Vigie",
      note: "On: Overlord shows and serves the to-dos, which Vigie holds. Off: no to-do surface exists.",
      section: "Vigie",
      tab: "integrations",
      value: "on",
    }),
    row({
      control: { k: "text", mono: true },
      id: "vigie.url",
      label: "Vigie address",
      note: "For every workspace on this Mac: where Vigie, the service that holds the todos, answers: http://localhost:7381 on this Mac, https://<server> for a remote one.",
      section: "Vigie",
      tab: "integrations",
      value: "http://localhost:7381",
      warning: "Vigie answered 503: db unopenable",
    }),
    row({
      id: "scout.source.slack",
      label: "Watch Slack",
      section: "Scouts",
      tab: "integrations",
    }),
    row({
      control: { k: "action", label: "Add a secret…" },
      id: "secret.key",
      key: { add: [], path: "~/.config/sops/age/keys.txt", recipient: "age1…", state: "missing" },
      label: "Key",
      section: "Secrets",
      tab: "security",
      value: null,
    }),
    row({
      control: { k: "secret" },
      id: "secret.perso.GITHUB_TOKEN",
      label: "GITHUB_TOKEN",
      sealed,
      section: "Secrets",
      tab: "security",
      value: null,
    }),
    ...PROMPT_ROWS,
  ],
  sections: [
    "Roles",
    "Task prompts",
    "Voice",
    "Models",
    "Sessions",
    "MCP servers",
    "Schedules",
    "Capacity",
    "Merge",
    "Vigie",
    "Scouts",
    "Secrets",
    "Experimental",
  ],
  tabs: [
    {
      groups: ["Roles", "Task prompts", "Voice", "Models", "Sessions", "Capacity"],
      id: "sessions",
      label: "Agents",
      lead: "Who runs, and on which model.",
    },
    {
      groups: ["MCP servers"],
      id: "tools",
      label: "MCP & skills",
      lead: "The MCP servers and skills installed for the workspace's sessions.",
    },
    { groups: ["Schedules"], id: "automation", label: "Automation", lead: "What runs by itself." },
    {
      groups: ["Vigie", "Scouts"],
      id: "integrations",
      label: "Integrations",
      lead: "The services overlord works with.",
    },
    { groups: ["Merge"], id: "merge", label: "Merge", lead: "How pull requests merge." },
    {
      groups: ["Secrets"],
      id: "security",
      label: "Security",
      lead: "Who may sign in here, and the sealed secrets the workspace's sessions read.",
    },
    {
      groups: ["Experimental"],
      id: "experimental",
      label: "Experimental",
      lead: "Features still being built. Each is off until it is ready; turn one on to try it.",
    },
  ],
};
