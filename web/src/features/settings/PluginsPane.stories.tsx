import type { Settings } from "@overlord/api/client/types.gen";
import {
  type MarketplacesView,
  marketplacesQuery,
  type PluginGithubTokenView,
  type PluginsView,
  pluginGithubTokenQuery,
  pluginSettingSuggestionsQuery,
  pluginSettingsQuery,
  pluginsQuery,
  type SettingSuggestionsView,
  type SuggestionProblem,
} from "@overlord/api/plugins/query";
import { settingsQuery } from "@overlord/api/settings/query";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fn } from "storybook/test";
import { PluginsPane } from "./PluginsPane";

const PROJECT = "/story/workspace";

const [reference] = REFERENCE_VIEW.plugins;

/** omp with Overlord's plugins installed by hand: journal on and awaiting review, decisions off. */
const INSTALLED: PluginsView = {
  ...REFERENCE_VIEW,
  plugins:
    reference === undefined
      ? []
      : [
          {
            ...reference,
            description: "The main session's activity as a live, filterable log.",
            grant: "needs_review",
            id: "journal@overlord",
            name: "journal",
            permissions: [{ kind: "sessions.read" }],
            version: "1.0.2",
          },
          {
            ...reference,
            description: "The Lavish pages waiting on your decision, the oldest first.",
            enabled: false,
            id: "decisions@overlord",
            name: "decisions",
          },
        ],
};

const OVERLORD = {
  name: "overlord",
  overlord: true,
  plugins: [
    {
      description: "The main session's activity as a live, filterable log.",
      id: "journal@overlord",
      installed: { enabled: true, mcp_servers: [], version: "1.0.2" },
      name: "journal",
      version: "1.0.2",
    },
    {
      description: "The Lavish pages waiting on your decision, the oldest first.",
      id: "decisions@overlord",
      installed: { enabled: false, mcp_servers: [], version: "1.0.0" },
      name: "decisions",
      version: "1.0.0",
    },
    {
      description: "A GitHub project board's open epics, most critical first.",
      id: "chantiers@overlord",
      installed: null,
      name: "chantiers",
      version: "1.0.0",
    },
  ],
  source: "Les-Sherpas/overlord-plugins",
  takes_token: true,
  token: { hint: "1234", name: "GH_MARKETPLACE_TOKEN", scope: "perso" as const, stored: true },
};

const AGENT_SKILLS = {
  name: "agent-skills",
  overlord: false,
  plugins: [
    {
      description: "Pipelines, engineering, communication, research and toolbox skills.",
      id: "agent-skills@agent-skills",
      installed: { enabled: true, mcp_servers: [], version: "3.2.0" },
      name: "agent-skills",
      version: null,
    },
  ],
  source: "Les-Sherpas/agent-skills",
  takes_token: true,
  token: null,
};

/** Settings → Security with two stored secrets: what a marketplace's token select offers. */
const SECRETS: Settings = {
  ...STORY_SETTINGS,
  rows: [
    ["perso", "GH_MARKETPLACE_TOKEN", "1234"],
    ["work", "LES_SHERPAS_READ_TOKEN", "9f2c"],
  ].map(([scope, name, hint]) => ({
    applies: "live",
    changed: false,
    control: { k: "secret" },
    id: `secret.${scope}.${name}`,
    label: name ?? "",
    note: "",
    sealed: {
      hint: hint ?? null,
      lastReadTs: null,
      refs: true,
      rotatedBy: null,
      rotatedTs: null,
      scope: scope === "work" ? "work" : "perso",
      scopeWide: [],
      setTs: 1,
      stored: true,
      usedBy: [],
    },
    section: "Security",
    set: [],
    source: "s",
    value: null,
    visible: true,
  })),
};

function seeded(plugins: PluginsView, marketplaces: MarketplacesView) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  queryClient.setQueryData(pluginsQuery(PROJECT).queryKey, plugins);
  queryClient.setQueryData(marketplacesQuery().queryKey, marketplaces);
  queryClient.setQueryData(settingsQuery(PROJECT).queryKey, SECRETS);
  return queryClient;
}

const meta = {
  title: "Organisms/Settings/PluginsPane",
  component: PluginsPane,
  args: { onSection: fn(), project: PROJECT },
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof PluginsPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Plugins from two marketplaces: each with its switch, the link to the marketplaces above them. */
export const Configured: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider
        client={seeded(INSTALLED, { marketplaces: [AGENT_SKILLS, OVERLORD], offered: null })}
      >
        <div className="w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
          <Story />
        </div>
      </QueryClientProvider>
    ),
  ],
};

/** omp has no marketplace yet: no plugin is listed, and the page points to Marketplaces. */
export const Empty: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider
        client={seeded(
          { ...REFERENCE_VIEW, plugins: [] },
          { marketplaces: [], offered: "Les-Sherpas/overlord-plugins" },
        )}
      >
        <div className="w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
          <Story />
        </div>
      </QueryClientProvider>
    ),
  ],
};

/** `Configured` on a phone: each plugin's name and facts on a line of their own, its controls under them. */
export const Phone: Story = {
  ...Configured,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};

const ACME_PROJECTS = [
  { detail: "acme/4", label: "Product roadmap", value: "acme/4" },
  { detail: "acme/12", label: "Platform reliability", value: "acme/12" },
  { detail: "acme/7", label: "Design system", value: "acme/7" },
  { detail: "octo-bot/2", label: "Personal tasks", value: "octo-bot/2" },
];

/** What GitHub says when a classic token without read:project asks for a board, once per projects field. */
const SCOPE_MESSAGE =
  "Your token has not been granted the required scopes to execute this query. The 'projectsV2' field requires one of the following scopes: ['read:project'], but your token has only been granted the: ['repo', 'read:org'] scopes.";

const NO_TOKEN: PluginGithubTokenView = {
  classic: false,
  hint: null,
  login: null,
  missing: [],
  problem: null,
  scopes: [],
  secret: "perso/PLUGIN_CHANTIERS_OVERLORD_GITHUB_TOKEN",
  set: false,
};

const OK_TOKEN: PluginGithubTokenView = {
  ...NO_TOKEN,
  classic: true,
  hint: "WXYZ",
  login: "octo-bot",
  scopes: ["read:org", "read:project", "repo"],
  set: true,
};

/**
 * Chantiers, which reads GitHub (`github.read`) and declares a Board setting with `suggest: "github-projects"`, its
 * suggestions and its own GitHub token as overlordd answers them.
 */
function chantiersStory(
  suggestions: SettingSuggestionsView,
  token: PluginGithubTokenView,
): NonNullable<Story["decorators"]> {
  return [
    (Story) => {
      const chantiers: PluginsView = {
        ...REFERENCE_VIEW,
        plugins:
          reference === undefined
            ? []
            : [
                {
                  ...reference,
                  id: "chantiers@overlord",
                  name: "chantiers",
                  permissions: [{ kind: "github.read", owners: ["acme"] }],
                  settings: [
                    {
                      default: "",
                      key: "board",
                      max: 100,
                      pattern: "^$|^[A-Za-z0-9_.-]+/[1-9][0-9]*$",
                      suggest: "github-projects",
                      title: "Board",
                      type: "text",
                    },
                  ],
                },
              ],
      };
      const queryClient = seeded(chantiers, { marketplaces: [OVERLORD], offered: null });
      queryClient.setQueryData(pluginSettingsQuery(PROJECT, "chantiers@overlord").queryKey, {
        values: { board: "acme/4" },
      });
      queryClient.setQueryData(
        pluginSettingSuggestionsQuery(PROJECT, "chantiers@overlord", "board").queryKey,
        suggestions,
      );
      queryClient.setQueryData(pluginGithubTokenQuery("chantiers@overlord").queryKey, token);
      return (
        <QueryClientProvider client={queryClient}>
          <div className="min-h-80 w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
            <Story />
          </div>
        </QueryClientProvider>
      );
    },
  ];
}

/** Chantiers' Board setting, `suggest: "github-projects"`: a combobox of the projects the user can read, narrowed as they type. */
export const BoardPicker: Story = {
  decorators: chantiersStory({ notes: [], problems: [], suggestions: ACME_PROJECTS }, NO_TOKEN),
};

/** No token of its own: the plugin reads GitHub with Overlord's accounts, and Set token offers one. */
export const GithubTokenUnset: Story = { ...BoardPicker };

/** A token of its own that reads as @octo-bot with every scope a board read needs. */
export const GithubTokenSet: Story = {
  decorators: chantiersStory({ notes: [], problems: [], suggestions: ACME_PROJECTS }, OK_TOKEN),
};

/** A token of its own without read:project: the row says what breaks and links the page that creates the right one. */
export const GithubTokenMissingScope: Story = {
  decorators: chantiersStory(
    { notes: [], problems: [], suggestions: ACME_PROJECTS },
    { ...OK_TOKEN, missing: ["read:project"], scopes: ["read:org", "repo"] },
  ),
};

/**
 * The board's projects could not be listed: the gh account octo-bot lacks read:project (GitHub said so once per
 * projects field: shown once, with the command that grants it), and Overlord's GitHub App lacks the Issues and
 * Projects read on acme (with its installation page).
 */
export const SuggestionProblems: Story = {
  decorators: chantiersStory(
    {
      notes: [],
      problems: [
        ...[1, 2].map(
          (): SuggestionProblem => ({
            code: "permission_denied",
            message: SCOPE_MESSAGE,
            github: {
              granted: ["repo", "read:org"],
              kind: "missing_scope",
              needed: ["read:project"],
              token: { kind: "account", name: "octo-bot" },
            },
            source: "gh account octo-bot",
            token: { kind: "account", name: "octo-bot" },
          }),
        ),
        {
          code: "permission_denied",
          message: "Resource not accessible by integration",
          github: {
            app: "overlord-acme",
            kind: "app_permissions",
            missing: ["issues: read", "organization_projects: read"],
            owner: "acme",
          },
          source: "Overlord's GitHub App overlord-acme",
          token: { kind: "app", name: "overlord-acme" },
        },
      ],
      suggestions: [],
    },
    NO_TOKEN,
  ),
};
