import { COMMITMENT, DECISION } from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { NOW, withPanel } from "../../../.storybook/app";
import { withDock } from "../../../.storybook/dock";
import { TODO } from "./fixtures";
import { TodoPanel } from "./TodoPanel";

const ROW = {
  band: TODO.band,
  channels: [TODO.source],
  reply: null,
  task: null,
  taskStatus: null,
  todo: TODO,
};

const meta = {
  args: {
    now: NOW,
    onClose: fn(),
    onLeave: fn(),
    onStay: fn(),
    ref: null,
    row: ROW,
    sessionChatLink: null,
  },
  component: TodoPanel,
  decorators: [
    withPanel,
    withDock,
    (Story) => (
      <div className="flex h-[46rem] w-96 flex-col overflow-y-auto border border-border bg-sidebar">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Inbox/TodoPanel",
} satisfies Meta<typeof TodoPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A todo in the dock's column: its chips, facts, source, follow-ups and actions. */
export const Default: Story = {};

/** The same in the dark. */
export const DefaultDark: Story = { globals: { theme: "dark" } };

/** A committed todo with a question and a commitment to answer. */
export const WithFollowups: Story = {
  args: {
    row: {
      ...ROW,
      todo: { ...TODO, commitment: "asked", followups: [DECISION, COMMITMENT], level: "HIGH" },
    },
  },
};

/** On a phone, in the dock's sheet: the actions as a pair and More. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
