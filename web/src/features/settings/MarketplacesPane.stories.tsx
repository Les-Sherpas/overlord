import type { Settings, Skill } from "@overlord/api/client/types.gen";
import { type MarketplacesView, marketplacesQuery } from "@overlord/api/plugins/query";
import { settingsQuery } from "@overlord/api/settings/query";
import { skillsQuery } from "@overlord/api/settings/skills";
import { STORY_SETTINGS } from "@overlord/core/settings/story-fixture";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MarketplacesPane } from "./MarketplacesPane";

const PROJECT = "/story/workspace";

/** Overlord's marketplace with a token, and a toolbox whose one plugin brings skills and an MCP server. */
const CONFIGURED: MarketplacesView = {
  marketplaces: [
    {
      name: "overlord",
      overlord: true,
      plugins: [
        {
          description: "The main session's activity as a live log.",
          id: "journal@overlord",
          installed: { enabled: true, mcp_servers: [], version: "1.0.2" },
          name: "journal",
          version: "1.0.2",
        },
        {
          description: "A project board's open epics.",
          id: "epics@overlord",
          installed: null,
          name: "epics",
          version: "1.0.0",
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

const SKILLS: Skill[] = ["release-notes", "triage", "write-tests"].map((name) => ({
  description: "",
  enabled: true,
  name,
  source: "toolbox",
}));

/** Settings → Security with one stored secret: what a token select offers. */
const SECRETS: Settings = {
  ...STORY_SETTINGS,
  rows: [
    {
      applies: "live",
      changed: false,
      control: { k: "secret" },
      id: "secret.perso.ACME_PLUGINS_TOKEN",
      label: "ACME_PLUGINS_TOKEN",
      note: "",
      sealed: {
        hint: "4f1a",
        lastReadTs: null,
        refs: true,
        rotatedBy: null,
        rotatedTs: null,
        scope: "perso",
        scopeWide: [],
        setTs: 1,
        stored: true,
        usedBy: [],
      },
      section: "Secrets",
      set: [],
      source: "s",
      tab: "security",
      value: null,
      visible: true,
    },
  ],
};

function seeded(marketplaces: MarketplacesView) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  queryClient.setQueryData(marketplacesQuery().queryKey, marketplaces);
  queryClient.setQueryData(skillsQuery().queryKey, { skills: SKILLS });
  queryClient.setQueryData(settingsQuery(PROJECT).queryKey, SECRETS);
  return queryClient;
}

const meta = {
  title: "Settings/MarketplacesPane",
  component: MarketplacesPane,
  args: { project: PROJECT },
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof MarketplacesPane>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Two marketplaces: what each provides, its token and its refresh, then the add form. */
export const Configured: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider client={seeded(CONFIGURED)}>
        <div className="w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
          <Story />
        </div>
      </QueryClientProvider>
    ),
  ],
};

/** omp has no marketplace yet: Overlord's is offered in the list with its token and its Add. */
export const Empty: Story = {
  decorators: [
    (Story) => (
      <QueryClientProvider
        client={seeded({ marketplaces: [], offered: "acme-labs/overlord-plugins" })}
      >
        <div className="w-full max-w-[52rem] bg-popover p-6 max-md:p-4">
          <Story />
        </div>
      </QueryClientProvider>
    ),
  ],
};

/** `Configured` on a phone: the token select takes its own line under its label. */
export const Phone: Story = {
  ...Configured,
  globals: { viewport: { isRotated: false, value: "mobile1" } },
};
