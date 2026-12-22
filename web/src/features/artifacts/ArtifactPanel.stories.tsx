import { type ArtifactView, artifactsQuery } from "@overlord/api/artifacts/api";
import snapshot from "@overlord/api/testing/fixtures/snapshot.json";
import type { Meta, StoryObj } from "@storybook/react-vite";
import type { QueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { expect, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { useDock, useDockCites } from "@/features/dock/DockProvider";
import { NEVER_ANSWERED } from "../../../.storybook/app";
import { STORY_PROJECT, withDock, withDockFrame, withDockTab } from "../../../.storybook/dock";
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

const REVIEW_PAGE = `data:text/html,${encodeURIComponent(`
  <body style="font:14px system-ui;margin:1.5rem">
    <h1>Billing options</h1>
    <button id="answer">Queue sample answer</button>
    <button id="sample">Sample paragraph</button>
    <p id="picker">Picker off</p>
    <script>
      const tell = (data) => parent.postMessage({ ...data, artifact_load_token: "story" }, "*");
      let picking = false;
      window.addEventListener("message", ({ data }) => {
        if (data.type === "overlord:citeElement") {
          picking = data.on;
          document.querySelector("#picker").textContent = picking ? "Picker on" : "Picker off";
        }
      });
      document.querySelector("#answer").onclick = () =>
        tell({ type: "lavish:queuePrompt", prompt: { prompt: "Sample answer" } });
      document.querySelector("#sample").onclick = ({ currentTarget }) => {
        if (!picking) return;
        const { x, y, width, height } = currentTarget.getBoundingClientRect();
        tell({ type: "overlord:element", rect: { x, y, width, height },
          selector: "#sample", tag: "button", text: "Sample paragraph" });
      };
      tell({ type: "overlord:ready" });
    </script><!--
`)}?artifact_load_token=story`;

/** What overlordd answers for the artifact: its list row and its frame. */
function served(state: State, src = PAGE) {
  return {
    "GET /api/artifacts": [
      {
        createdTs: 1_800_000_000,
        endedTs: state === "open" ? null : 1_800_000_100,
        file: "/Users/octocat/w/.lavish/billing/index.html",
        files: ["/Users/octocat/w/.lavish/billing/index.html"],
        id: ID,
        kind: "lavish",
        pr: null,
        project: null,
        session: "Ann",
        slug: "billing",
        state,
        ticketTitle: null,
        title: "Billing options",
        updatedTs: 1_800_000_000,
      },
    ] satisfies ArtifactView[],
    [`POST /api/artifacts/${ID}/frame`]: {
      revision: 1,
      src,
      state,
      title: "Billing options",
    },
  };
}

const meta = {
  args: { artifactId: ID, project: STORY_PROJECT },
  component: ArtifactPanel,
  decorators: [withDockTab, withDock],
  parameters: { api: served("open"), docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Organisms/Artifacts/ArtifactPanel",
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

function ReviewClosureDemo({ artifactId, project }: { artifactId: string; project: string }) {
  const { registerCiteChannel } = useDockCites();
  const [chat, setChat] = useState(false);
  const [answers, setAnswers] = useState(0);
  useEffect(() => {
    if (!chat) {
      return;
    }
    return registerCiteChannel("Ann", {
      cite: () => setAnswers((count) => count + 1),
      queued: new Set<string>(),
    });
  }, [chat, registerCiteChannel]);
  return (
    <>
      <ArtifactPanel artifactId={artifactId} project={project} />
      {chat ? (
        <p role="status">Chat received {answers} answers.</p>
      ) : (
        <Button onClick={() => setChat(true)} size="inline">
          Mount author chat
        </Button>
      )}
    </>
  );
}

const review = served("open", REVIEW_PAGE);

/** A synthetic review with an offline author chat and Agentation enabled. */
export const ReviewClosure: Story = {
  parameters: {
    api: {
      ...review,
      "GET /api/artifacts": served("ended")["GET /api/artifacts"],
      "GET /api/snapshot": {
        ...snapshot,
        sections: { ...snapshot.sections, agentation: true },
      },
      [`POST /api/artifacts/${ID}/end`]: null,
    },
    host: "page",
    seed: (client: QueryClient) =>
      client.setQueryData(artifactsQuery(STORY_PROJECT).queryKey, review["GET /api/artifacts"]),
  },
  render: (args) => <ReviewClosureDemo {...args} />,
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
