import type { Meta, StoryObj } from "@storybook/react-vite";
import { Runs } from "./Runs";

const meta = {
  args: { expression: "0 8 * * 1-5" },
  component: Runs,
  title: "Molecules/Schedules/Runs",
} satisfies Meta<typeof Runs>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A cron expression said in words. */
export const InWords: Story = {};

/** One the words cannot say: as written, in mono. */
export const AsWritten: Story = { args: { expression: "*/7 3-5 1,15 * *" } };
