import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withReading } from "../../../.storybook/frame";
import { KeyHints } from "./KeyHints";
import { Underline } from "./Underline";

const meta = {
  args: {
    armLine: null,
    disabled: null,
    error: null,
    holding: null,
    id: "under",
    idleKeys: <KeyHints tickets="tasks" />,
    onDismiss: fn(),
    route: null,
  },
  component: Underline,
  decorators: [withReading("wide", "@container")],
  title: "Molecules/Chat/Underline",
} satisfies Meta<typeof Underline>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Idle: what Enter does, the editor's other keys on the right. */
export const Idle: Story = {};

/** A turn runs, Steer checked: where Enter sends. */
export const Steering: Story = { args: { route: "steer" } };

/** Queued after the turn. */
export const Queueing: Story = { args: { route: "queue" } };

/** A first stop press is armed. */
export const StopArmed: Story = {
  args: { armLine: "Press Stop again to stop the turn", route: "stop" },
};

/** An upload holds the send. */
export const Holding: Story = { args: { holding: "Waiting for demo.mov to upload" } };

/** Nothing can be sent, in the warn tone. */
export const Disabled: Story = {
  args: { disabled: "Ann isn't running: restart it to write to it" },
};

/** A refusal, with Dismiss. */
export const Refused: Story = {
  args: { error: "Couldn't send: the network dropped the request. The message stays in the box." },
};

/** The dark theme. */
export const SteeringDark: Story = { args: { route: "steer" }, globals: { theme: "dark" } };
