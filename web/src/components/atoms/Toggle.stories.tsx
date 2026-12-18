import type { Meta, StoryObj } from "@storybook/react-vite";
import { BoldIcon } from "lucide-react";
import { expect, fn } from "storybook/test";
import { Toggle } from "@/components/atoms/Toggle";

const meta = {
  title: "Atoms/Toggle",
  component: Toggle,
  args: { "aria-label": "Bold", children: <BoldIcon />, onPressedChange: fn() },
  argTypes: {
    size: { control: "inline-radio", options: ["default", "sm", "lg"] },
    variant: { control: "inline-radio", options: ["default", "outline"] },
  },
} satisfies Meta<typeof Toggle>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A two-state button, such as a formatting mark; a click presses it. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    const toggle = canvas.getByRole("button", { name: "Bold" });
    await userEvent.click(toggle);
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
    await expect(args.onPressedChange).toHaveBeenCalledOnce();
  },
};

/** Bordered, for a toggle that stands alone. */
export const Outline: Story = { args: { variant: "outline" } };

/** A toggle with a text label instead of an icon: the meta's `aria-label` and icon are dropped. */
export const WithText: Story = {
  args: { variant: "outline" },
  render: ({ "aria-label": _label, children: _icon, ...args }) => (
    <Toggle {...args}>Wrap lines</Toggle>
  ),
};
