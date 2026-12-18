import type { Meta, StoryObj } from "@storybook/react-vite";
import { withReading } from "../../../.storybook/frame";
import { TargetLine } from "./TargetLine";

const meta = {
  args: {
    session: "Ann",
    turn: {
      activity: "bash: bun test src/auth",
      busy: true,
      startedAt: Date.now() - 74_000,
      stopped: false,
    },
  },
  component: TargetLine,
  decorators: [withReading("wide")],
  title: "Molecules/Chat/TargetLine",
} satisfies Meta<typeof TargetLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A turn running: whom the box writes to, what it is doing and for how long. */
export const Working: Story = {};

/** Idle: whom the box writes to, nothing more. */
export const Idle: Story = {
  args: { turn: { activity: null, busy: false, startedAt: null, stopped: false } },
};

/** The session's process is gone. */
export const Stopped: Story = {
  args: { turn: { activity: null, busy: false, startedAt: null, stopped: true } },
};

/** On a phone. */
export const WorkingOnAPhone: Story = { args: { phone: true } };

/** The dark theme. */
export const WorkingDark: Story = { globals: { theme: "dark" } };
