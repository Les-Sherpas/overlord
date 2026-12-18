import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withReading } from "../../../.storybook/frame";
import { Unsent } from "./Unsent";

const TEXT = "Rebase #742 onto main and rerun the gate.";

const meta = {
  args: {
    dismiss: fn(),
    resend: fn(),
    sent: {
      body: { message: TEXT },
      cid: "c1",
      entry: { at: Date.now(), id: null, key: "user:c1", role: "user", text: TEXT, ts: null },
      error: null,
      queue: null,
      status: "sending",
    },
    session: "Ann",
  },
  component: Unsent,
  decorators: [withReading("wide", "flex flex-col")],
  title: "Organisms/Chat/Unsent",
} satisfies Meta<typeof Unsent>;

export default meta;
type Story = StoryObj<typeof meta>;

/** On its way: the message, dimmed, until the agent echoes it. */
export const Sending: Story = {};

/** Refused: why, with Retry and Dismiss. */
export const Failed: Story = {
  args: {
    sent: {
      ...meta.args.sent,
      error: "the network dropped the request",
      status: "failed",
    },
  },
};

/** The dark theme. */
export const FailedDark: Story = { ...Failed, globals: { theme: "dark" } };
