import type { Meta, StoryObj } from "@storybook/react-vite";
import { Separator } from "@/components/ui/separator";

const meta = {
  title: "UI/Separator",
  component: Separator,
} satisfies Meta<typeof Separator>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Splits stacked groups. */
export const Horizontal: Story = {
  render: (args) => (
    <div className="flex w-64 flex-col gap-3 text-sm">
      <span>Profile</span>
      <Separator {...args} />
      <span>Passkeys</span>
    </div>
  ),
};

/** Splits inline items; it stretches to the row's height. */
export const Vertical: Story = {
  args: { orientation: "vertical" },
  render: (args) => (
    <div className="flex h-5 items-center gap-3 text-sm">
      <span>Docs</span>
      <Separator {...args} />
      <span>Source</span>
    </div>
  ),
};
