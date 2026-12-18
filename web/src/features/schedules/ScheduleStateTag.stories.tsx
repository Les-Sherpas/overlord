import type { Meta, StoryObj } from "@storybook/react-vite";
import { ScheduleStateTag } from "./ScheduleStateTag";

const meta = {
  args: { state: "on" },
  component: ScheduleStateTag,
  title: "Molecules/Schedules/ScheduleStateTag",
} satisfies Meta<typeof ScheduleStateTag>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every state: `[on]` ok, `[paused]` quiet, `[to enable]` info for an agent's proposal. */
export const States: Story = {
  render: () => (
    <div className="flex flex-col items-start gap-2">
      <ScheduleStateTag state="on" />
      <ScheduleStateTag state="paused" />
      <ScheduleStateTag state="to-enable" />
    </div>
  ),
};

/** The same in the dark. */
export const StatesDark: Story = { ...States, globals: { theme: "dark" } };
