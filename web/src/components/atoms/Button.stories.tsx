import type { Meta, StoryObj } from "@storybook/react-vite";
import { ArrowRightIcon, PlusIcon } from "lucide-react";
import { expect, fn } from "storybook/test";
import { Button } from "@/components/atoms/Button";

const meta = {
  title: "Atoms/Button",
  component: Button,
  args: { children: "Save changes", onClick: fn() },
  argTypes: {
    size: {
      control: "select",
      options: ["default", "xs", "sm", "lg", "icon", "icon-xs", "icon-sm", "icon-lg"],
    },
    variant: {
      control: "select",
      options: ["default", "outline", "secondary", "ghost", "destructive", "link"],
    },
  },
} satisfies Meta<typeof Button>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The one main action of a view; a click calls `onClick` once. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Save changes" }));
    await expect(args.onClick).toHaveBeenCalledOnce();
  },
};

/** A second action beside the main one, such as Cancel. */
export const Outline: Story = { args: { children: "Cancel", variant: "outline" } };

/** A quiet action in a dense row; bordered here, not transparent (DESIGN.md). */
export const Ghost: Story = { args: { children: "Show all", variant: "ghost" } };

/** An action that destroys data; pair it with a confirmation. */
export const Destructive: Story = { args: { children: "Delete", variant: "destructive" } };

/** An action that reads as inline text. */
export const Link: Story = { args: { children: "View the log", variant: "link" } };

/** The size scale, 24 to 36px; touch screens raise every size to 44px. */
export const Sizes: Story = {
  render: (args) => (
    <div className="flex items-center gap-2">
      <Button {...args} size="xs">
        Extra small
      </Button>
      <Button {...args} size="sm">
        Small
      </Button>
      <Button {...args}>Default</Button>
      <Button {...args} size="lg">
        Large
      </Button>
    </div>
  ),
};

/** Icon only: the accessible name comes from `aria-label`. */
export const Icon: Story = {
  args: { "aria-label": "Add", children: <PlusIcon />, size: "icon", variant: "outline" },
};

/** An icon after the label: `data-icon="inline-end"` tightens the padding on that side. */
export const WithIcon: Story = {
  args: {
    children: (
      <>
        Continue
        <ArrowRightIcon data-icon="inline-end" />
      </>
    ),
  },
};

/** An action that cannot run yet: greyed, and the pointer passes over it. */
export const Disabled: Story = {
  args: { disabled: true },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("button", { name: "Save changes" })).toBeDisabled();
  },
};
