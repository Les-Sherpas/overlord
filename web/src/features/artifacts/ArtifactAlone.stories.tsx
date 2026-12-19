import type { Meta, StoryObj } from "@storybook/react-vite";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { ArtifactAlone } from "./ArtifactAlone";

const ID = "art-k3j9x2qd";

/** The page as a story draws it: a data URL that says `overlord:ready` as the bridge would. */
const PAGE = `data:text/html,${encodeURIComponent(
  '<body style="font:14px system-ui;margin:1.5rem"><h1 style="font-size:1.25rem">Billing options</h1><p>Three plans, compared.</p>' +
    '<script>parent.postMessage({ type: "overlord:ready", artifact_load_token: "story" }, "*")</script><!--',
)}?artifact_load_token=story`;

function served(state: "open" | "ended") {
  return {
    "GET /api/artifacts": [
      {
        createdTs: 1_800_000_000,
        endedTs: state === "open" ? null : 1_800_000_100,
        file: "/Users/octocat/w/.lavish/billing/index.html",
        files: ["/Users/octocat/w/.lavish/billing/index.html"],
        kind: "lavish",
        pr: null,
        project: null,
        ticketTitle: null,
        id: ID,
        session: "Ann",
        slug: "billing",
        state,
        title: "Billing options",
        updatedTs: 1_800_000_000,
      },
    ],
    [`POST /api/artifacts/${ID}/frame`]: {
      revision: 1,
      src: PAGE,
      state,
      title: "Billing options",
    },
  };
}

const meta = {
  args: { artifactId: ID, project: "/test/workspace" },
  component: ArtifactAlone,
  decorators: [
    (Story) => (
      <div className="flex h-screen w-full flex-col">
        <Story />
      </div>
    ),
  ],
  parameters: { api: served("open"), docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Pages/Artifacts/ArtifactAlone",
} satisfies Meta<typeof ArtifactAlone>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An artifact in its own window, its review open. */
export const Open: Story = {};

/** Its review over: read-only. */
export const Ended: Story = { parameters: { api: served("ended") } };

/** The page not loaded yet. */
export const Loading: Story = {
  parameters: { api: { ...served("open"), [`POST /api/artifacts/${ID}/frame`]: NEVER_ANSWERED } },
};

/** The dark theme. */
export const OpenDark: Story = { globals: { theme: "dark" } };
