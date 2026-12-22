/** Fixtures the Settings stories share: what overlordd answers for MCP servers, Mimic, plugins, skills and roles. */

import type {
  McpServer,
  MimicState,
  RoleAccess,
  RoleV1,
  Skill,
} from "@overlord/api/client/types.gen";
import type { MarketplacesView } from "@overlord/api/plugins/query";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { SAMPLE_ASSEMBLY } from "@overlord/api/testing/prompts";
import { blastOf, PART_TEXTS, PARTS, ROLES, WORKER_REVISIONS } from "@overlord/api/testing/roles";
import type { Group } from "@overlord/core/settings/rows";
import { settingsSections } from "@overlord/core/settings/sections";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";

export const mcpServer = (o: Partial<McpServer> & Pick<McpServer, "name">): McpServer => ({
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

export const MCP_SERVERS: McpServer[] = [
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

export const MIMIC_RUNNING: MimicState = {
  checkedAt: Date.now() - 20_000,
  fallbackReady: true,
  models: ["auto", "auto-eco", "auto-max", "claude-sonnet-5-5"],
  status: "running",
  url: "http://localhost:8787",
};

/** Two invented marketplaces: Overlord's with a token, and a toolbox whose one plugin brings skills. */
export const MARKETPLACES: MarketplacesView = {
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

export const SKILLS: Skill[] = [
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
  verb("subject_close", "Close a ticket for good once its work is done."),
];
const MERGE_READS = [
  verb("merge_status", "Read the merge board: every live slot by repository and base."),
  verb("merge_plan", "Read the order the orchestrator calls slots in."),
];

/** What the roles may name, with one server and one skill turned off, and each role's verbs. */
export const ROLE_ACCESS: RoleAccess = {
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
        verb("merge_review", "Record the self-review of your slot's head."),
        verb("merge_update", "Change your merge slot: mark it ready, give its new head."),
        verb("merge_cancel", "Cancel your merge slot when its pull request will not merge."),
        ...MERGE_READS,
      ],
    },
    { role: "documentalist", verbs: TICKET_VERBS },
    {
      role: "orchestrator",
      verbs: [
        verb("merge_call", "Call a ready slot to merge."),
        verb("merge_revoke", "Revoke a call."),
        ...MERGE_READS,
      ],
    },
  ],
  verbsError: null,
};

/** Every read the Settings page makes, answered from the fixtures above. */
export const SETTINGS_API = {
  "GET /api/mimic": MIMIC_RUNNING,
  "GET /api/mcp-servers": { servers: MCP_SERVERS },
  "GET /api/models": {
    efforts: {
      "anthropic/claude-opus-5": ["auto", "off", "low", "high"],
      "anthropic/claude-sonnet-5": ["auto", "off", "low", "high"],
      "mimic/claude-opus-5-5": ["auto", "off", "medium", "high", "xhigh"],
      "mimic/claude-sonnet-5-5": ["auto", "off", "low", "high"],
      "mimic/claude-haiku-5-5": [],
      "openai-codex/gpt-6.1-terra": ["auto", "off", "low", "medium", "high", "xhigh", "max"],
    },
    models: [
      "openai-codex/gpt-6.1-terra",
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
};

/** Role `id` of the fixture's roles. */
export function roleOf(id: string): RoleV1 {
  const found = ROLES.roles.find((r) => r.role === id);
  if (found === undefined) {
    throw new Error(`no role ${id} in the fixture`);
  }
  return found;
}

/** The Roles section of the fixture's settings. */
export function rolesGroup(): Group {
  const found = settingsSections(STORY_SETTINGS).find((s) => s.id === "roles")?.group;
  if (found === undefined) {
    throw new Error("no Roles section in the story fixture");
  }
  return found;
}
