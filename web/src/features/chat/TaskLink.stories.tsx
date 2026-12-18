import type { Meta, StoryObj } from "@storybook/react-vite";
import { TaskLabel, TaskLink } from "./TaskLink";

const TASK = { id: "H", slug: "fix-login", title: "Fix the login redirect loop" };

const meta = {
  args: { project: "/test/workspace", task: TASK },
  component: TaskLink,
  title: "Molecules/Chat/TaskLink",
} satisfies Meta<typeof TaskLink>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The task a session is on, as the chat's head links it: its title, then its id. */
export const Link: Story = {};

/** A long title ends on an ellipsis in its column. */
export const LongTitle: Story = {
  args: {
    className: "max-w-64",
    task: {
      ...TASK,
      title: "Bring every story of the chat in line with the shell and the design system",
    },
  },
};

/** The label alone, as a phone's title block draws it under the session's name. */
export const Label: Story = { render: (args) => <TaskLabel task={args.task} /> };

/** The dark theme. */
export const LinkDark: Story = { globals: { theme: "dark" } };
