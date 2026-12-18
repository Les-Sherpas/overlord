import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { RouteChooser, RouteControl } from "./RouteControl";

const meta = {
  args: { busy: true, disabled: false, onChange: fn(), value: "steer" },
  component: RouteControl,
  decorators: [
    (Story) => (
      <div className="@container flex h-80 w-96 items-end justify-end">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/RouteControl",
} satisfies Meta<typeof RouteControl>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A turn runs: where the next message goes, Steer checked; the menu says each destination in words. */
export const Steer: Story = {};

/** Queued after the turn. */
export const Queue: Story = { args: { value: "queue" } };

/** Stop: the next press stops the turn, in the danger tone. */
export const Stop: Story = { args: { value: "stop" } };

/** Idle: nothing to route. */
export const Idle: Story = { args: { busy: false, value: null } };

/** A phone's chooser in place of the control. */
export const PhoneChooser: Story = { render: (args) => <RouteChooser {...args} /> };

/** The dark theme. */
export const SteerDark: Story = { globals: { theme: "dark" } };
