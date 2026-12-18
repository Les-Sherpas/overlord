import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { Checkbox } from "@/components/atoms/Checkbox";
import { Label } from "@/components/atoms/Label";

const meta = {
  title: "Atoms/Checkbox",
  component: Checkbox,
  args: { onCheckedChange: fn() },
  render: (args) => (
    <Label className="text-sm">
      <Checkbox {...args} />
      Email me a weekly summary
    </Label>
  ),
} satisfies Meta<typeof Checkbox>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A yes/no choice that takes effect when the form is saved; a click toggles it. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    const box = canvas.getByRole("checkbox", { name: "Email me a weekly summary" });
    await userEvent.click(box);
    await expect(box).toBeChecked();
    await expect(args.onCheckedChange).toHaveBeenCalledOnce();
  },
};

/** The choice already made. */
export const Checked: Story = { args: { defaultChecked: true } };

/** A choice that cannot change here. */
export const Disabled: Story = { args: { disabled: true } };
