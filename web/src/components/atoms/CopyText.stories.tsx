import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { CopyText } from "@/components/atoms/CopyText";

const meta = {
  title: "Atoms/CopyText",
  component: CopyText,
  args: { label: "ticket id", text: "ovl-4821" },
} satisfies Meta<typeof CopyText>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A short value in monospace as a button that copies it; the copy mark shows on hover or focus. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Copy ticket id ovl-4821" })).toBeVisible();
  },
};

/** `shown` draws a shorter text than the button copies. */
export const Shortened: Story = {
  args: { label: "merge slot", shown: "#452", text: "merge-slot-452" },
};
