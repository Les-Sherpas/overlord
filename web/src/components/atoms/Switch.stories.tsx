import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { Label } from "@/components/atoms/Label";
import { Switch } from "@/components/atoms/Switch";

const meta = {
  title: "Atoms/Switch",
  component: Switch,
  args: { onCheckedChange: fn() },
  argTypes: { size: { control: "inline-radio", options: ["default", "sm"] } },
  render: (args) => (
    <Label className="text-sm">
      <Switch {...args} />
      Upgrade automatically
    </Label>
  ),
} satisfies Meta<typeof Switch>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A setting that applies the moment it flips, with no save step. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    const toggle = canvas.getByRole("switch", { name: "Upgrade automatically" });
    await userEvent.click(toggle);
    await expect(toggle).toBeChecked();
    await expect(args.onCheckedChange).toHaveBeenCalledOnce();
  },
};

/** The small size, for dense rows. */
export const Small: Story = { args: { size: "sm" } };

/** A setting that cannot change here. */
export const Disabled: Story = { args: { defaultChecked: true, disabled: true } };
