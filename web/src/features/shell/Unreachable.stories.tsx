import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { Unreachable } from "./Unreachable";

const meta = {
  args: { error: new TypeError("Failed to fetch"), onRetry: fn() },
  component: Unreachable,
  parameters: { layout: "fullscreen" },
  title: "Organisms/Shell/Unreachable",
} satisfies Meta<typeof Unreachable>;

export default meta;
type Story = StoryObj<typeof meta>;

/** overlordd did not answer: what may be wrong, the browser's own words under it, and a retry. */
export const MacAsleep: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Try again" }));
    await expect(args.onRetry).toHaveBeenCalled();
  },
};

/** The same in the dark. */
export const MacAsleepDark: Story = { globals: { theme: "dark" } };

/** An error with no words: no footer line. */
export const NoDetail: Story = { args: { error: new Error("") } };
