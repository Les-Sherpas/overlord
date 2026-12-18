import type { Meta, StoryObj } from "@storybook/react-vite";
import { InlineCode } from "@/components/atoms/InlineCode";

const meta = {
  title: "Atoms/InlineCode",
  component: InlineCode,
  args: { children: "overlord todo add" },
  render: (args) => (
    <p className="max-w-prose text-sm">
      Add one with <InlineCode {...args} /> or let a scout find it.
    </p>
  ),
} satisfies Meta<typeof InlineCode>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Code in interface text: a muted chip that follows the surrounding size. */
export const Default: Story = {};

/** Code in rendered Markdown: em-sized, on the reading code ground. */
export const Prose: Story = { args: { variant: "prose" } };
