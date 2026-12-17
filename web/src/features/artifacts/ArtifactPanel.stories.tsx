import type { Decorator, Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { expect, within } from "storybook/test";
import { useDock } from "@/features/dock/DockProvider";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { ArtifactPanel } from "./ArtifactPanel";

const ID = "art-k3j9x2qd";

/**
 * The artifact's page as a story draws it (Storybook runs no lavish): a data URL that says `overlord:ready` as the bridge
 * would. The load token rides in the URL's query, which a data URL's body also carries: an open comment swallows it.
 */
const PAGE = `data:text/html,${encodeURIComponent(
  '<body style="font:14px system-ui;margin:1.5rem"><h1 style="font-size:1.25rem">Billing options</h1>' +
    "<p>Three ways to bill the Pro plan.</p>" +
    '<script>parent.postMessage({ type: "overlord:ready", artifact_load_token: "story" }, "*")</script><!--',
)}?artifact_load_token=story`;

/** A page taller than any frame it is drawn in: forty sections, each one screen of text, to scroll through. */
const LONG_PAGE = `data:text/html,${encodeURIComponent(
  '<body style="font:14px system-ui;margin:1.5rem">' +
    Array.from(
      { length: 40 },
      (_, i) =>
        `<section style="min-height:20rem"><h2 id="s${i}">Section ${i + 1}</h2><p>Text of section ${i + 1}.</p></section>`,
    ).join("") +
    '<script>parent.postMessage({ type: "overlord:ready", artifact_load_token: "story" }, "*")</script><!--',
)}?artifact_load_token=story`;

type State = "open" | "ended" | "archived";

/** What overlordd answers for the artifact: its list row and its frame. */
function served(state: State, src = PAGE) {
  return {
    "GET /api/artifacts": [
      {
        createdTs: 1_800_000_000,
        endedTs: state === "open" ? null : 1_800_000_100,
        file: "/Users/octocat/w/.lavish/billing/index.html",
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
      src,
      state,
      title: "Billing options",
    },
  };
}

/**
 * A tab body's box: the dock's default column (384px) is the narrowest it is drawn in, a sheet on a tablet 30rem. With
 * `parameters.host: "page"` the story draws the whole window, the dock beside a page.
 */
const column: Decorator = (Story, { parameters }) =>
  parameters.host === "page" ? (
    <div className="flex h-screen w-full flex-col">
      <Story />
    </div>
  ) : (
    <div className="flex h-[36rem] w-96 flex-col border">
      <Story />
    </div>
  );

const meta = {
  args: { artifactId: ID, project: "/test/workspace" },
  component: ArtifactPanel,
  decorators: [column, withDock],
  parameters: { api: served("open"), docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Artifacts/ArtifactPanel",
} satisfies Meta<typeof ArtifactPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Open: Story = {
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByRole("button", { name: "End review" })).toBeInTheDocument();
  },
};

export const Loading: Story = {
  parameters: {
    api: {
      "GET /api/artifacts": NEVER_ANSWERED,
      [`POST /api/artifacts/${ID}/frame`]: NEVER_ANSWERED,
    },
  },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByText("Opening the artifact…")).toBeInTheDocument();
    await expect(panel.queryByText(ID)).toBeNull();
  },
};

export const Ended: Story = {
  parameters: { api: served("ended") },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByText(/This review has ended/u),
    ).toBeInTheDocument();
  },
};

export const Archived: Story = {
  parameters: { api: served("archived") },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByText(/This artifact is archived/u),
    ).toBeInTheDocument();
  },
};

/** A page longer than the panel: it scrolls inside the frame. */
export const Long: Story = { parameters: { api: served("open", LONG_PAGE) } };

/** The long page once its review ended: read-only, and still scrolls. */
export const LongEnded: Story = { parameters: { api: served("ended", LONG_PAGE) } };

/** The artifact opened in the dock beside a page, as a published one opens: the dock draws the Artifacts tab itself. */
function OpenedInDock({ artifactId }: { readonly artifactId: string }) {
  const { openArtifact } = useDock();
  useEffect(() => openArtifact(artifactId), [openArtifact, artifactId]);
  return <p className="text-muted-foreground text-sm">The page</p>;
}

/** The long page in the dock's Artifacts tab, as the session page shows it: a column at the desk, a sheet on a phone. */
export const LongInDock: Story = {
  decorators: [withDockFrame],
  parameters: { api: served("open", LONG_PAGE), host: "page" },
  render: ({ artifactId }) => <OpenedInDock artifactId={artifactId} />,
};

/** The long page in the dock once its review ended. */
export const LongEndedInDock: Story = {
  decorators: [withDockFrame],
  parameters: { api: served("ended", LONG_PAGE), host: "page" },
  render: ({ artifactId }) => <OpenedInDock artifactId={artifactId} />,
};

export const Failed: Story = {
  parameters: {
    api: {
      ...served("open"),
      [`POST /api/artifacts/${ID}/frame`]: {
        body: { error: "lavish is not answering" },
        status: 502,
      },
    },
  },
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByRole("alert")).toHaveTextContent(
      "The artifact viewer isn't running.",
    );
    await expect(panel.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  },
};
