import { SAMPLE_ASSEMBLY } from "@overlord/api/testing/prompts";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen } from "storybook/test";
import { STORY_PROJECT } from "../../../.storybook/dock";
import { RoleFinalPrompt } from "./RoleFinalPrompt";

const meta = {
  args: { profile: "worker", project: STORY_PROJECT },
  component: RoleFinalPrompt,
  decorators: [
    (Story) => (
      <div className="w-[56rem] rounded-md border border-border bg-card">
        <Story />
      </div>
    ),
  ],
  parameters: { api: { "GET /api/roles/worker/assembly": SAMPLE_ASSEMBLY } },
  title: "Features/Prompts/RoleFinalPrompt",
} satisfies Meta<typeof RoleFinalPrompt>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The worker role's preview as a settings pane draws it: wide, the sources a column beside the text. */
export const Worker: Story = {
  play: async () => {
    await expect(await screen.findByText("overlord · worker · house-style")).toBeVisible();
  },
};

export const WorkerDark: Story = { ...Worker, globals: { theme: "dark" } };
