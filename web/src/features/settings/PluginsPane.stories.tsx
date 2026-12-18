import type { Settings } from "@overlord/api/client/types.gen";
import {
  type MarketplacesView,
  marketplacesQuery,
  type PluginsView,
  pluginSettingSuggestionsQuery,
  pluginSettingsQuery,
  pluginsQuery,
} from "@overlord/api/plugins/query";
import { settingsQuery } from "@overlord/api/settings/query";
import { REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fn } from "storybook/test";
import { PluginSettingsPane, PluginsPane } from "./PluginsPane";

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

/** Chantiers' Board setting, `suggest: "github-projects"`: a combobox of the projects the user can read, narrowed as they type. */
export const BoardPicker: Story = {
  decorators: [
    (Story) => {
      const queryClient = new QueryClient({
        defaultOptions: { queries: { retry: false, staleTime: Infinity } },
      });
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
      queryClient.setQueryData(pluginsQuery(PROJECT).queryKey, chantiers);
      queryClient.setQueryData(pluginSettingsQuery(PROJECT, "chantiers@overlord").queryKey, {
        values: { board: "acme-co/4" },
      });
      queryClient.setQueryData(
        pluginSettingSuggestionsQuery(PROJECT, "chantiers@overlord", "board").queryKey,
        {
          notes: [],
          suggestions: [
            { detail: "acme-co/4", label: "Product roadmap", value: "acme-co/4" },
            { detail: "acme-co/12", label: "Platform reliability", value: "acme-co/12" },
            { detail: "acme-co/7", label: "Design system", value: "acme-co/7" },
            { detail: "jdoe/2", label: "Personal tasks", value: "jdoe/2" },
          ],
        },
      );
      return (
        <QueryClientProvider client={queryClient}>
          <div className="min-h-80 w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
            <PluginSettingsPane project={PROJECT} />
            <Story />
          </div>
        </QueryClientProvider>
      );
    },
  ],
  render: () => <></>,
};
