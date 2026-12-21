import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { CopyButton } from "./CopyButton";

const meta = {
  title: "Molecules/CopyButton",
  component: CopyButton,
  args: { label: "the command", text: "bun run check" },
} satisfies Meta<typeof CopyButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An icon button: its name says what it copies, then says "Copied" with a check. */
export const Icon: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Copy the command" })).toBeVisible();
  },
};

/** With a visible word, for where an icon alone would be missed. */
export const Labelled: Story = { args: { children: "Copy", size: "inline" } };

/** The quiet variant, for a control beside a block of text. */
export const Ghost: Story = { args: { size: "control", variant: "ghost" } };
