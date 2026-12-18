import { userSchedule } from "@overlord/api/testing/schedules";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { ScheduleMenu } from "./ScheduleMenu";

const meta = {
  args: {
    onEdit: fn(),
    schedule: userSchedule({ name: "morning-digest", title: "Morning digest" }),
  },
  component: ScheduleMenu,
  decorators: [withPanel],
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button"));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  title: "Molecules/Schedules/ScheduleMenu",
} satisfies Meta<typeof ScheduleMenu>;

export default meta;
type Story = StoryObj<typeof meta>;

/** An enabled schedule: Run now, Pause, Edit, then Delete apart. */
export const Enabled: Story = {};

/** The same in the dark. */
export const EnabledDark: Story = { globals: { theme: "dark" } };

/** Paused: Resume, and no Run now. */
export const Paused: Story = {
  args: {
    schedule: userSchedule({ enabled: false, name: "weekly-report", title: "Weekly report" }),
  },
};

/** An agent's proposal: Enable. */
export const Proposal: Story = {
  args: {
    schedule: userSchedule({
      enabled: false,
      name: "stale-branches",
      proposed_by: "worker-9",
      title: "Clean stale branches",
    }),
  },
};
