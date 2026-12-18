import snapshot from "@overlord/api/testing/fixtures/snapshot.json";
import {
  SAMPLE_ASSEMBLY,
  SAMPLE_PROMPT,
  SAMPLE_PROMPT_UNLABELLED,
  SAMPLE_SESSION,
  SAMPLE_STATUS,
} from "@overlord/api/testing/prompts";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { expect, screen } from "storybook/test";
import { useDock } from "@/features/dock/DockProvider";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { SessionPromptTab } from "./SessionPromptTab";

const API = {
  "GET /api/roles/worker/assembly": SAMPLE_ASSEMBLY,
  [`GET /api/sessions/${SAMPLE_SESSION}/status`]: SAMPLE_STATUS,
  [`GET /api/sessions/${SAMPLE_SESSION}/system-prompt`]: SAMPLE_PROMPT,
  "GET /api/snapshot": snapshot,
};

/**
 * A page with the dock beside it, `session`'s Prompt tab opened as the chat's Prompt button opens it: the dock draws
 * `SessionPromptTab` in its column, as it does live.
 */
function PromptDock({ session }: { readonly session: string }) {
  const open = useDock().prompts.open;
  useEffect(() => open(session), [open, session]);
  return <p className="text-sm text-muted-foreground">The chat with {session}.</p>;
}

const meta = {
  args: { session: SAMPLE_SESSION },
  component: SessionPromptTab,
  decorators: [withDockFrame, withDock],
  parameters: { api: API, layout: "fullscreen" },
  render: (args) => <PromptDock session={args.session} />,
  title: "Organisms/Prompts/SessionPromptTab",
} satisfies Meta<typeof SessionPromptTab>;

export default meta;
type Story = StoryObj<typeof meta>;

/** omp labelled its blocks: every piece under its source, the tools folded below. */
export const Labelled: Story = {
  play: async () => {
    await expect(await screen.findByText("repo · context file · AGENTS.md")).toBeVisible();
  },
};

export const LabelledDark: Story = { ...Labelled, globals: { theme: "dark" } };

/** An omp that sends no labels: Overlord's texts alone are labelled, and the session prompt file's @ import is said. */
export const OverlordLabelsOnly: Story = {
  parameters: {
    api: {
      ...API,
      [`GET /api/sessions/${SAMPLE_SESSION}/system-prompt`]: SAMPLE_PROMPT_UNLABELLED,
    },
  },
};

/** The session is not running: why, and Read again. */
export const NotRunning: Story = {
  parameters: {
    api: {
      ...API,
      [`GET /api/sessions/${SAMPLE_SESSION}/system-prompt`]: {
        body: { error: `${SAMPLE_SESSION} is not running` },
        status: 409,
      },
    },
  },
};
