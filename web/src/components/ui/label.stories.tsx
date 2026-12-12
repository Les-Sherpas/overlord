import type { Meta, StoryObj } from "@storybook/react-vite";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

const meta = {
  title: "UI/Label",
  component: Label,
  args: { children: "Display name", htmlFor: "label-story-name" },
} satisfies Meta<typeof Label>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Names a native input through `htmlFor`; a click on it focuses the input. */
export const Default: Story = {
  render: (args) => (
    <div className="flex w-64 flex-col gap-2">
      <Label {...args} />
      <Input id="label-story-name" placeholder="Ada" />
    </div>
  ),
};
