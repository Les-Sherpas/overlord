import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Legend } from "./Legend";

const meta = {
  title: "Atoms/Legend",
  component: Legend,
  args: {
    parts: [
      { count: 6, label: "open", tone: "info" },
      { count: 0, label: "waiting", tone: "warn" },
      { count: 1, label: "failed", tone: "destructive" },
      { count: 9, label: "merged", tone: "ok" },
    ],
  },
} satisfies Meta<typeof Legend>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A part with nothing in it draws nothing: "waiting" is absent. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getAllByRole("listitem")).toHaveLength(3);
  },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
