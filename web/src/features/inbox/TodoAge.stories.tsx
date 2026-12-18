import type { Meta, StoryObj } from "@storybook/react-vite";
import { NOW } from "../../../.storybook/app";
import { TODO } from "./fixtures";
import { TodoAge } from "./TodoAge";

const HOUR = 3600;
const at = (hoursAgo: number) => NOW / 1000 - hoursAgo * HOUR;

const meta = {
  args: { now: NOW, todo: { ...TODO, cited_ts: at(3) } },
  component: TodoAge,
  decorators: [
    (Story) => (
      <div className="flex items-center gap-2">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Inbox/TodoAge",
} satisfies Meta<typeof TodoAge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Age column: how long ago the message it rests on came. */
export const Column: Story = {};

/** Past a week: the day instead. */
export const PastAWeek: Story = { args: { todo: { ...TODO, cited_ts: at(24 * 20) } } };

/** The panel's (`verb`): who asked, and when. */
export const Worded: Story = { args: { verb: true } };

/** A commitment due tomorrow: the deadline first. */
export const Due: Story = {
  args: { todo: { ...TODO, cited_ts: at(3), commitment: "asked", due_ts: at(-24) }, verb: true },
};

/** Overdue: the deadline in the destructive triplet. */
export const Overdue: Story = {
  args: { todo: { ...TODO, cited_ts: at(72), commitment: "asked", due_ts: at(48) }, verb: true },
};

/** The same in the dark. */
export const OverdueDark: Story = { ...Overdue, globals: { theme: "dark" } };

/** A phone's second line: the bare span, `3h`. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
