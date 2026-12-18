import type { Meta, StoryObj } from "@storybook/react-vite";
import { AlignCenterIcon, AlignLeftIcon, AlignRightIcon } from "lucide-react";
import { expect } from "storybook/test";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";

const meta = {
  title: "Atoms/ToggleGroup",
  component: ToggleGroup,
  args: { "aria-label": "Text alignment", defaultValue: ["left"], variant: "outline" },
  argTypes: {
    orientation: { control: "inline-radio", options: ["horizontal", "vertical"] },
    size: { control: "inline-radio", options: ["default", "sm", "lg"] },
    variant: { control: "inline-radio", options: ["default", "outline"] },
  },
  render: (args) => (
    <ToggleGroup {...args}>
      <ToggleGroupItem aria-label="Align left" value="left">
        <AlignLeftIcon />
      </ToggleGroupItem>
      <ToggleGroupItem aria-label="Align centre" value="center">
        <AlignCenterIcon />
      </ToggleGroupItem>
      <ToggleGroupItem aria-label="Align right" value="right">
        <AlignRightIcon />
      </ToggleGroupItem>
    </ToggleGroup>
  ),
} satisfies Meta<typeof ToggleGroup>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One of a few mutually exclusive modes; pressing one releases the other. */
export const Default: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Align right" }));
    await expect(canvas.getByRole("button", { name: "Align right" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(canvas.getByRole("button", { name: "Align left" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  },
};

/** Joined segments: `spacing={0}` merges the borders. */
export const Joined: Story = { args: { spacing: 0 } };

/** Several modes on at once. */
export const Multiple: Story = { args: { defaultValue: ["left", "right"], multiple: true } };
