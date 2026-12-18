import type { Meta, StoryObj } from "@storybook/react-vite";
import { Kbd } from "@/components/atoms/Kbd";

const meta = {
  title: "Atoms/Kbd",
  component: Kbd,
  args: { children: "Esc" },
} satisfies Meta<typeof Kbd>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One key named in help text or a tooltip. */
export const Default: Story = {};

/** The lighter key in the running text of the composer's hints; hidden on a touch screen. */
export const Hint: Story = {
  args: { children: "Enter", variant: "hint" },
  render: (args) => (
    <p className="text-xs text-muted-foreground">
      <Kbd {...args} /> starts a new turn
    </p>
  ),
};
