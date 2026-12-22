import { FixedNow } from "@overlord/core/now";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { When } from "./When";

const NOW = new Date(2026, 11, 22, 0, 1).getTime();

const meta = {
  title: "Atoms/When",
  component: When,
  args: { at: new Date(2026, 11, 22).getTime() },
  decorators: [
    (Story) => (
      <FixedNow value={NOW}>
        <Story />
      </FixedNow>
    ),
  ],
} satisfies Meta<typeof When>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Said today: the time alone, the full date and time on hover. */
export const Today: Story = {
  play: async ({ canvasElement }) => {
    const time = canvasElement.querySelector("time");
    await expect(time).toBeVisible();
    await expect(time?.querySelector("[data-day]")).toBeNull();
  },
};

/** Said before today: the day, then the time. */
export const EarlierDay: Story = {
  args: { at: new Date(2026, 11, 19, 12).getTime() },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("time [data-day]")).toBeVisible();
  },
};

/** The dark theme. */
export const TodayDark: Story = { globals: { theme: "dark" } };
