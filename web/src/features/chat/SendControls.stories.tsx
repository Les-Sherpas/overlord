import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { SendControls } from "./SendControls";

const meta = {
  args: {
    armed: false,
    blocked: false,
    busy: false,
    holding: null,
    live: true,
    onPress: fn(),
    phone: false,
    route: null,
    setRoute: fn(),
  },
  component: SendControls,
  decorators: [
    (Story) => (
      <div className="@container flex h-72 w-96 items-end justify-end">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/SendControls",
} satisfies Meta<typeof SendControls>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Idle: Send alone. */
export const Idle: Story = {};

/** A turn runs, Steer checked: the route control, then Steer. */
export const Steering: Story = { args: { busy: true, route: "steer" } };

/** Queued for after the turn. */
export const Queueing: Story = { args: { busy: true, route: "queue" } };

/** Stop, first press armed: the second stops the turn. */
export const StopArmed: Story = { args: { armed: true, busy: true, route: "stop" } };

/** An image still being prepared holds the send. */
export const Holding: Story = { args: { holding: "Waiting for the image to be ready" } };

/** Nothing to send. */
export const Blocked: Story = { args: { blocked: true } };

/** A phone: the chooser in place of the control. */
export const SteeringOnAPhone: Story = { args: { busy: true, phone: true, route: "steer" } };

/** The dark theme. */
export const SteeringDark: Story = {
  args: { busy: true, route: "steer" },
  globals: { theme: "dark" },
};
