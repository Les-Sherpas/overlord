import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { When } from "./When";

const meta = {
  title: "Atoms/When",
  component: When,
  args: { at: Date.now() - 5 * 60_000 },
} satisfies Meta<typeof When>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Said today: the time alone, the full date and time on hover. */
export const Today: Story = {
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("time [data-day]")).toBeNull();
  },
};

/** Said before today: the day, then the time. */
export const EarlierDay: Story = { args: { at: Date.now() - 3 * 86_400_000 } };

/** The dark theme. */
export const TodayDark: Story = { globals: { theme: "dark" } };
