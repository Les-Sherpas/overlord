import type { Meta, StoryObj } from "@storybook/react-vite";
import { TaskChip } from "./TaskChip";

const meta = {
  args: { task: { id: "H", slug: "fix-login", title: "Fix the login redirect loop" } },
  component: TaskChip,
  decorators: [
    (Story) => (
      <p className="w-80 text-sm leading-relaxed">
        Picked up <Story /> after the review.
      </p>
    ),
  ],
  title: "Molecules/Chat/TaskChip",
} satisfies Meta<typeof TaskChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A task in running text: its title then its id, a link to its panel. */
export const Inline: Story = {};

/** A task from before ids: the title alone. */
export const NoId: Story = {
  args: { task: { id: null, slug: "old-task", title: "An older task" } },
};

/** A long title wraps with the text, the chip's fill cloned on each line. */
export const Wrapping: Story = {
  args: {
    task: {
      id: "K2",
      slug: "storybook",
      title: "Bring every story of the chat in line with the shell and the design system",
    },
  },
};

/** The dark theme. */
export const InlineDark: Story = { globals: { theme: "dark" } };
