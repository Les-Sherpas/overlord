import { getApiPartsByIdQueryKey } from "@overlord/api/client/@tanstack/react-query.gen";
import type {
  McpServer,
  MimicState,
  PartV1,
  RoleAccess,
  Settings,
  Skill,
} from "@overlord/api/client/types.gen";
import type { MarketplacesView } from "@overlord/api/plugins/query";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { SAMPLE_ASSEMBLY } from "@overlord/api/testing/prompts";
import {
  blastOf,
  PART_TEXTS,
  PARTS,
  ROLES,
  ROLES_WITH_MISSING_PART,
  WORKER_REVISIONS,
} from "@overlord/api/testing/roles";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { expect, fn, screen, userEvent, waitFor, within } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";
import { SettingsPage } from "./SettingsPage";

/** The page as the route drives it: the section and the search held in state where the URL would hold them. */
function Driven({ section, query }: { readonly section: string; readonly query: string }) {
  const [view, setView] = useState({ q: query, section });
  return (
    <SettingsPage
      onQuery={(q) => setView((v) => ({ ...v, q }))}
      onSection={(id) => setView((v) => ({ ...v, section: id }))}
      project="/test/workspace"
      query={view.q}
      section={view.section}
    />
  );
}

const mcpServer = (o: Partial<McpServer> & Pick<McpServer, "name">): McpServer => ({
  args: [],
  checking: false,
  enabled: true,
  envNames: [],
  headerNames: [],
  loginable: false,
  managed: false,
  state: "mounted",
  transport: "http",
  ...o,
});

const MCP_SERVERS: McpServer[] = [
  mcpServer({
    name: "exa",
    tools: 4,
    url: "https://mcp.exa.ai/mcp?tools=web_search_exa,crawling_exa",
  }),
  mcpServer({
    loginable: true,
    name: "linear",
    state: "needs-login",
    url: "https://mcp.linear.app/mcp",
  }),
  mcpServer({
    error:
      "HTTP 401 missing_authorization_header: https://mcp.cal.com/mcp?client_id=overlord_settings_panel_session_token_refresh",
    name: "calcom",
    state: "error",
    url: "https://mcp.cal.com/mcp",
  }),
  mcpServer({
    args: ["-y", "@modelcontextprotocol/server-filesystem", "/Users/octocat/work"],
    command: "npx",
    enabled: false,
    name: "local",
    state: "disabled",
    transport: "stdio",
  }),
  mcpServer({
    args: ["-y", "@upstash/context7-mcp"],
    command: "npx",
    name: "context7",
    tools: 2,
    transport: "stdio",
  }),
  mcpServer({
    loginable: true,
    name: "google_workspace_perso_account",
    tools: 12,
    url: "https://mcp.google.com/mcp",
  }),
  mcpServer({
    args: ["mcp"],
    command: "/Users/octocat/.local/share/overlord/bin/overlord",
    managed: true,
    name: "overlord",
    tools: 30,
    transport: "stdio",
  }),
];

const MIMIC_RUNNING: MimicState = {
  checkedAt: Date.now() - 20_000,
  fallbackReady: true,
  models: ["auto", "auto-eco", "auto-max", "claude-sonnet-5-5"],
  status: "running",
  url: "http://localhost:8787",
};

/** The tools tab with every section the page draws itself. */
const TOOLS_SETTINGS: Settings = {
  ...STORY_SETTINGS,
  tabs: STORY_SETTINGS.tabs.map((tab) =>
    tab.id === "tools"
      ? { ...tab, groups: ["MCP servers", "Skills", "Plugins", "Marketplaces"] }
      : tab,
  ),
};

/** Two invented marketplaces: Overlord's with a token, and a toolbox whose one plugin brings skills. */
const MARKETPLACES: MarketplacesView = {
  marketplaces: [
    {
      name: "overlord",
      overlord: true,
      plugins: [
        {
          description: "Shows the plugin contract at work.",
          id: "reference@overlord",
          installed: { enabled: true, mcp_servers: [], version: "1.0.0" },
          name: "reference",
          version: "1.0.0",
        },
        {
          description: "The main session's activity as a live log.",
          id: "journal@overlord",
          installed: null,
          name: "journal",
          version: "1.0.2",
        },
      ],
      source: "acme-labs/overlord-plugins",
      takes_token: true,
      token: { hint: "4f1a", name: "ACME_PLUGINS_TOKEN", scope: "perso", stored: true },
    },
    {
      name: "toolbox",
      overlord: false,
      plugins: [
        {
          description: "Engineering and writing skills.",
          id: "toolbox@toolbox",
          installed: { enabled: true, mcp_servers: ["tracker"], version: "2.1.0" },
          name: "toolbox",
          version: null,
        },
      ],
      source: "acme-labs/toolbox",
      takes_token: true,
      token: null,
    },
  ],
  offered: null,
};

const SKILLS: Skill[] = [
  {
    description: "Writes the notes of a release.",
    enabled: true,
    name: "release-notes",
    source: "toolbox",
  },
  { description: "Sorts new issues by urgency.", enabled: true, name: "triage", source: "toolbox" },
  {
    description: "Adds the unit tests a change lacks.",
    enabled: false,
    name: "write-tests",
    source: "toolbox",
  },
  {
    description: "Drafts a reply in the house style.",
    enabled: true,
    name: "reply",
    source: "~/.agents/skills",
  },
  { description: "Reviews a diff.", enabled: true, name: "review", source: null },
];

const verb = (name: string, summary: string) => ({ name, summary });
const TICKET_VERBS = [
  verb("subject_note", "Add a milestone note to your ticket's record."),
  verb("subject_set_title", "Rename a ticket: the short title the panel shows for it."),
  verb("subject_wait", "Declare what your ticket waits on before it can go on."),
  verb("subject_close", "Close a ticket for good once its work is done."),
];
const MERGE_READS = [
  verb("merge_status", "Read the merge board: every live slot by repository and base."),
  verb("merge_plan", "Read the order the orchestrator calls slots in."),
];

/** What the roles may name, with one server and one skill turned off, and each role's verbs. */
const ROLE_ACCESS: RoleAccess = {
  servers: ["calcom", "exa", "linear", "notion", "slack"],
  serversOff: ["calcom"],
  sessions: [{ current: false, name: "Ann", role: "worker" }],
  skills: [
    "brainstorm",
    "bugfix",
    "cite-or-refuse",
    "debug-systematically",
    "feature",
    "harden-plan",
    "lavish",
    "research",
    "review-pr",
    "sanitize",
    "scan-code-quality",
    "ui-ux-playbook",
  ],
  skillsOff: ["lavish"],
  verbs: [
    {
      role: "lead",
      verbs: [
        verb("subject_open", "Open a ticket and dispatch a session to it."),
        ...TICKET_VERBS,
        verb("pin_add", "Pin a note the user will need."),
        ...MERGE_READS,
      ],
    },
    {
      role: "worker",
      verbs: [
        ...TICKET_VERBS,
        verb(
          "merge_order",
          "Order a merge slot as soon as you know your ticket opens a pull request.",
        ),
        verb("merge_update", "Change your merge slot: mark it ready, give its new head."),
        verb("merge_cancel", "Cancel your merge slot when its pull request will not merge."),
        ...MERGE_READS,
      ],
    },
    { role: "documentalist", verbs: TICKET_VERBS },
    {
      role: "reviewer",
      verbs: [verb("review_verdict", "Give your verdict on a pull request."), ...MERGE_READS],
    },
    {
      role: "orchestrator",
      verbs: [
        verb("merge_call", "Call a ready slot to merge."),
        verb("merge_revoke", "Revoke a call."),
        ...MERGE_READS,
      ],
    },
    {
      role: "sweeper",
      verbs: [
        verb("pin_list", "Read the Keep in mind notes."),
        verb("pin_resolve", "Close a note whose end condition you verified."),
        ...MERGE_READS,
      ],
    },
  ],
  verbsError: null,
};

const meta = {
  title: "Features/Settings/SettingsPage",
  component: SettingsPage,
  args: {
    onQuery: fn(),
    onSection: fn(),
    project: "/test/workspace",
    query: "",
    section: "merge",
  },
  // The shell's page area: its scroller, its padding.
  decorators: [
    (Story) => (
      <SidebarProvider className="h-svh min-h-0 bg-card">
        <div className="min-h-0 min-w-0 flex-1 overflow-y-auto p-4" id="page">
          <Story />
        </div>
      </SidebarProvider>
    ),
  ],
  render: (args) => <Driven query={args.query} section={args.section} />,
  parameters: {
    api: {
      "GET /api/auth/passkeys": [],
      "GET /api/mimic": MIMIC_RUNNING,
      "GET /api/mcp-servers": { servers: MCP_SERVERS },
      "GET /api/models": {
        models: [
          "anthropic/claude-opus-5",
          "anthropic/claude-sonnet-5",
          "mimic/claude-opus-5-5",
          "mimic/claude-sonnet-5-5",
          "mimic/claude-haiku-5-5",
        ],
        no_tool_choice: [],
      },
      "GET /api/plugins": REFERENCE_VIEW,
      "GET /api/plugins/marketplaces": MARKETPLACES,
      "GET /api/skills": { skills: SKILLS },
      "GET /api/skills/dropped-entries": { entries: [] },
      "GET /api/settings": STORY_SETTINGS,
      "GET /api/roles": ROLES,
      "GET /api/parts": { parts: PARTS },
      "GET /api/role-access": ROLE_ACCESS,
      ...Object.fromEntries(
        Object.entries(PART_TEXTS).map(([id, text]) => [`GET /api/parts/${id}`, text]),
      ),
      "GET /api/parts/worker/revisions": WORKER_REVISIONS,
      "POST /api/parts/common/preview": blastOf("common", "voice"),
      "GET /api/roles/worker/assembly": SAMPLE_ASSEMBLY,
    },
    docs: { story: { inline: false, height: "48rem" } },
    layout: "fullscreen",
  },
} satisfies Meta<typeof SettingsPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Merge open: the auto-merge option first, then the admin merge ladder and the other merge rows. */
export const Merge: Story = {};

/** Every row that differs from its default, under its section's name. */
export const Changed: Story = { args: { section: "changed" } };

/** A search across the sections: the matches grouped by section, no section current. */
export const Search: Story = { args: { query: "merge", section: "" } };

/** Secrets while the key is missing: a neutral mark in the list, a callout under the title. */
export const SecretsAlert: Story = { args: { section: "secrets" } };

/** Vigie's address while Vigie does not answer: the field described in neutral text, the fault in one callout. */
export const VigieAddress: Story = { args: { section: "vigie" } };

/** Appearance open: the colour theme (select, import, export, remove), then the cats. */
export const Appearance: Story = { args: { section: "appearance" } };

/** Models open: the models no role holds, then the providers' rows (the fallback). */
export const Models: Story = { args: { section: "models" } };

/** Sessions open: the workspace's name and the reviewers' pool. */
export const Sessions: Story = { args: { section: "sessions" } };

/** Roles open: the roles, the main session's parts in reading order. */
export const Roles: Story = { args: { section: "roles" } };

/** A worker's parts with its own part opened in place: its rules, their origin and examples, its footer. */
export const RolesWorkerOpen: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Worker/u }));
    await screen.findByRole("list", { name: "Rules of Worker" });
  },
};

/** A worker's Model tab: its model and effort following the main session's, and what a new worker starts on. */
export const RolesWorkerModel: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    await userEvent.click(await screen.findByRole("tab", { name: "Model" }));
    await screen.findByText(/^A new worker starts on/u);
  },
};

/** The reviewer's Model tab: a model and an effort of its own, the effort picker open on omp's levels. */
export const RolesReviewerEffort: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Reviewer/u }));
    await userEvent.click(await screen.findByRole("tab", { name: "Model" }));
    await userEvent.click(await screen.findByRole("combobox", { name: "Effort" }));
    await screen.findByRole("option", { name: "xhigh" });
  },
};

/** Opens the worker's own part in a worker's stack, read from the history fixture. */
async function openWorkerPart() {
  const roles = await screen.findByRole("list", { name: "Roles" });
  await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
  const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
  await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Worker/u }));
}

const HISTORY_API = {
  "POST /api/parts/worker/preview": blastOf("worker", "ticket"),
};

/** The worker part's history open: its saves newest first, the save before now against the text now. */
export const RolesPartHistory: Story = {
  args: { section: "roles" },
  parameters: { api: HISTORY_API },
  play: async () => {
    await openWorkerPart();
    await userEvent.click(await screen.findByRole("button", { name: "Worker history" }));
    await screen.findByRole("region", { name: "Revision 2 against now" });
  },
};

/** Rule `ticket`'s history open on its earlier wording, its restore waiting for the confirm. */
export const RolesRuleHistoryRestore: Story = {
  args: { section: "roles" },
  parameters: { api: HISTORY_API },
  play: async () => {
    await openWorkerPart();
    await userEvent.click(await screen.findByRole("button", { name: "Rule ticket history" }));
    const history = await screen.findByRole("region", { name: "History of rule ticket" });
    const saves = await within(history).findByRole("list", { name: "Saves of rule ticket" });
    await userEvent.click(within(saves).getAllByRole("button")[1] as HTMLElement);
    await userEvent.click(within(history).getByRole("button", { name: "Restore revision 2" }));
    await screen.findByRole("dialog", { name: "Restore rule ticket of “Worker” to revision 2?" });
  },
};

/** An edit of the Common prompt waits for its confirm: the roles, sessions, rules and diff it reaches. */
export const RolesSharedConfirm: Story = {
  args: { section: "roles" },
  play: async () => {
    const parts = await screen.findByRole("list", { name: "Parts a main session reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Common prompt/u }));
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule voice" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule voice: text" }), " Always.");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByRole("dialog", { name: "Change “Common prompt” for 6 roles?" });
  },
};

/** A worker's stack naming a part the workspace no longer has: the row marked missing, its removal, the prompt's fault. */
export const RolesMissingPart: Story = {
  args: { section: "roles" },
  parameters: { api: { "GET /api/roles": ROLES_WITH_MISSING_PART } },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    await screen.findByRole("button", { name: "Remove missing part retired-part from the stack" });
  },
};

/** A shared part's page: who wrote it, every role with where it reads it and its actions, then its text. */
export const RolesSharedPage: Story = {
  args: { section: "roles" },
  play: async () => {
    const shared = await screen.findByRole("list", { name: "Shared parts" });
    await userEvent.click(within(shared).getByRole("button", { name: /^Merge procedure/u }));
    await screen.findByRole("list", { name: "Rules of Merge procedure" });
  },
};

/** The Used by overview: every part by every role, each cell the part's place in the role's stack. */
export const RolesUsedBy: Story = {
  args: { section: "roles" },
  play: async () => {
    const shared = await screen.findByRole("list", { name: "Shared parts" });
    await userEvent.click(within(shared).getByRole("button", { name: /^Used by/u }));
    await screen.findByRole("region", { name: "Used by" });
  },
};

/** A shared part edited in place in a worker's stack: the panel that names who saving reaches, and its fork. */
export const RolesSharedInPlace: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Merge procedure/u }));
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule slot-order" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule slot-order: text" }), " First.");
    await screen.findByRole("region", { name: "This part is shared" });
  },
};

/** A fork of the merge procedure for the worker waits for its confirm. */
export const RolesForkConfirm: Story = {
  args: { section: "roles" },
  // A fork copies the text as the worker reads it: no role's prompt changes.
  parameters: { api: { "POST /api/parts/merge/preview": { ...blastOf("merge", "x"), roles: [] } } },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Merge procedure/u }));
    await userEvent.click(await screen.findByRole("button", { name: "Fork for Worker" }));
    await screen.findByRole("dialog", { name: "Fork “Merge procedure” for Worker?" });
  },
};

/** Make shared, on the worker's own part: what moves, the new part's name, who reads it and where. */
export const RolesPromote: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Worker/u }));
    await userEvent.click(await screen.findByRole("button", { name: "Make shared…" }));
    const form = await screen.findByRole("dialog", { name: "Make part of “Worker” shared" });
    await userEvent.click(await within(form).findByRole("checkbox", { name: "ask" }));
    await userEvent.type(within(form).getByRole("textbox", { name: /^Title/u }), "Ask basics");
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "ask-basics");
  },
};

/** The worker part as another tab saved it while rule `ask` was being edited here: its text, at revision 4. */
const WORKER_SAVED_ELSEWHERE = (() => {
  const worker = PART_TEXTS.worker as PartV1;
  return {
    ...worker,
    part: { ...worker.part, revision: 4 },
    rules: worker.rules.map((r) =>
      r.id === "ask"
        ? { ...r, edited: true, template: "Ask only what the code and the notes cannot answer." }
        : r,
    ),
  } satisfies PartV1;
})();

/**
 * A rule's draft refused at its save: the text was saved elsewhere since the draft opened. The text now, then reapply
 * or drop; Save stays off until one is taken.
 */
export const RolesDraftMoved: Story = {
  args: { section: "roles" },
  parameters: {
    api: { "GET /api/parts/worker": WORKER_SAVED_ELSEWHERE },
    // The editor opened on the text as it was: the cache holds it until the save reads the part again.
    seed: (queryClient: QueryClient) => {
      const key = getApiPartsByIdQueryKey({
        path: { id: "worker" },
        query: { project: "/test/workspace" },
      });
      queryClient.setQueryDefaults(key, { staleTime: Number.POSITIVE_INFINITY });
      queryClient.setQueryData(key, PART_TEXTS.worker);
    },
  },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    const parts = await screen.findByRole("list", { name: "Parts a worker reads" });
    await userEvent.click(within(parts).getByRole("button", { name: /^\d+\s*Worker/u }));
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Mine.");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Changed since you opened it");
  },
};

/** A worker's Access tab: its servers and skills under their setting, name by name, then its verbs. */
export const RolesAccess: Story = {
  args: { section: "roles" },
  play: async () => {
    const roles = await screen.findByRole("list", { name: "Roles" });
    await userEvent.click(within(roles).getByRole("button", { name: /^Worker/u }));
    await userEvent.click(await screen.findByRole("tab", { name: "Access" }));
  },
};

/** A link saved before the split (`?settings=roles-models`) opens Models. */
export const OldRolesModelsLink: Story = {
  args: { section: "roles-models" },
  play: async () => {
    const heading = await screen.findByRole("heading", { level: 2, name: "Models" });
    await waitFor(() => expect(heading).toBeVisible());
  },
};

/** Task prompts open: the one-shot prompts no session reads, each opening with what reads it and when. */
export const TaskPrompts: Story = { args: { section: "task-prompts" } };

/** Voice open: the text the `voice` tool serves, overridden here. */
export const Voice: Story = { args: { section: "voice" } };

/** A link saved while prompts had their own section (`?section=prompts`) opens Task prompts. */
export const OldPromptsLink: Story = {
  args: { section: "prompts" },
  play: async () => {
    const heading = await screen.findByRole("heading", { level: 2, name: "Task prompts" });
    await waitFor(() => expect(heading).toBeVisible());
  },
};

/** Models with Mimic set up: its address and key among the providers' rows, its card beside them, the choosers kept. */
export const ModelsWithMimic: Story = {
  args: { section: "models" },
  parameters: { api: { "GET /api/mimic": MIMIC_RUNNING } },
  play: async () => {
    const card = await screen.findByRole("region", { name: "Mimic" });
    await waitFor(() => expect(card).toBeVisible());
    await expect(screen.getByText("Fallback model on a provider refusal")).toBeVisible();
  },
};

/** Mimic does not answer: the card says why and how to bring it back. */
export const ModelsMimicDown: Story = {
  args: { section: "models" },
  parameters: {
    api: {
      "GET /api/mimic": {
        ...MIMIC_RUNNING,
        detail: "Mimic unreachable at http://localhost:8787: connection refused",
        models: [],
        status: "unreachable",
      },
    },
  },
  play: async () => {
    await expect(await screen.findByText("Not answering")).toBeVisible();
  },
};

/** Schedules: one line per schedule, its switch and Edit beside the words. */
export const Schedules: Story = { args: { section: "schedules" } };

/** MCP & skills: the Overlord server in its own card, the others below with a status dot and aligned controls. */
export const McpAndSkills: Story = { args: { section: "mcp-servers" } };

/** Skills: the skills omp loads, filtered by source and words. */
export const SkillsSection: Story = {
  args: { section: "skills" },
  parameters: { api: { "GET /api/settings": TOOLS_SETTINGS } },
};

/** Plugins: every plugin the marketplaces offer, each with its switch. */
export const PluginsSection: Story = {
  args: { section: "plugins" },
  parameters: { api: { "GET /api/settings": TOOLS_SETTINGS } },
};

/** Marketplaces: each marketplace with what it provides, its token and its refresh, then the add form. */
export const MarketplacesSection: Story = {
  args: { section: "marketplaces" },
  parameters: { api: { "GET /api/settings": TOOLS_SETTINGS } },
};
