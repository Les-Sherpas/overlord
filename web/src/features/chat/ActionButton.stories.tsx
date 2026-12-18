import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { ActionButton } from "./ActionButton";

const meta = {
  args: { armed: false, blocked: false, holding: null, onPress: fn(), route: null },
  component: ActionButton,
  decorators: [
    (Story) => (
      <div className="@container flex w-96 justify-end">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/ActionButton",
} satisfies Meta<typeof ActionButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Idle: Send. */
export const Send: Story = {};

/** Steer while a turn runs. */
export const Steer: Story = { args: { route: "steer" } };

/** Queue after the turn. */
export const Queue: Story = { args: { route: "queue" } };

/** Stop, then Stop again once armed. */
export const Stop: Story = { args: { route: "stop" } };
export const StopArmed: Story = { args: { armed: true, route: "stop" } };

/** Nothing to send. */
export const Blocked: Story = { args: { blocked: true } };

/** Waiting for an upload. */
export const Holding: Story = { args: { holding: "Waiting for demo.mov to upload" } };

/** The dark theme, every route. */
export const RoutesDark: Story = {
  globals: { theme: "dark" },
  render: (args) => (
    <div className="flex gap-2">
      <ActionButton {...args} />
      <ActionButton {...args} route="steer" />
      <ActionButton {...args} route="queue" />
      <ActionButton {...args} route="stop" />
    </div>
  ),
};
