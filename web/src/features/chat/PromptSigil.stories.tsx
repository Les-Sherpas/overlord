import type { Meta, StoryObj } from "@storybook/react-vite";
import { PromptSigil } from "./PromptSigil";

const meta = {
  args: { route: null },
  component: PromptSigil,
  title: "Molecules/Chat/PromptSigil",
} satisfies Meta<typeof PromptSigil>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Idle: the shell's prompt. */
export const Prompt: Story = {};

/** A turn runs: the checked destination's glyph, Steer. */
export const Steer: Story = { args: { route: "steer" } };

/** Queue. */
export const Queue: Story = { args: { route: "queue" } };

/** Stop. */
export const Stop: Story = { args: { route: "stop" } };
