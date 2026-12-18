import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { Callout } from "./Callout";

const meta = {
  title: "Molecules/Callout",
  component: Callout,
  args: {
    tone: "note",
    title: "This restarts the node",
    children: "Sessions on it end now; they start again from their brief.",
  },
} satisfies Meta<typeof Callout>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A standing note on a setting that loses data or cannot be undone: neutral ink, read with its row. */
export const Note: Story = {};

/** A fault to fix now: the danger tone, announced as it appears. */
export const Fault: Story = {
  args: {
    tone: "fault",
    title: "Not saved",
    children: "overlordd refused the write: the store is locked.",
  },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("alert")).toHaveTextContent("Not saved");
  },
};

/** A fault the owner can put away: the X in the corner dismisses it. */
export const Dismissible: Story = {
  args: {
    tone: "fault",
    title: "Not saved",
    children: "overlordd refused the write: the store is locked.",
    onDismiss: { label: "Dismiss the error", dismiss: fn() },
  },
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Dismiss the error" }));
    await expect(args.onDismiss?.dismiss).toHaveBeenCalledOnce();
  },
};
