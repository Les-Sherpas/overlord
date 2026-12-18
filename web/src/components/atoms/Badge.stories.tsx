import type { Meta, StoryObj } from "@storybook/react-vite";
import { CheckIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";

const meta = {
  title: "Atoms/Badge",
  component: Badge,
  args: { children: "Draft" },
  argTypes: {
    font: { control: "inline-radio", options: ["sans", "mono"] },
    shape: { control: "inline-radio", options: ["pill", "square"] },
    variant: {
      control: "select",
      options: [
        "default",
        "secondary",
        "destructive",
        "outline",
        "ghost",
        "link",
        "accent",
        "ok",
        "warn",
        "info",
        "purple",
      ],
    },
  },
} satisfies Meta<typeof Badge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A short label beside a heading. */
export const Default: Story = {};

/** A fact that should not draw the eye, such as a count. */
export const Secondary: Story = { args: { children: "3 open", variant: "secondary" } };

/** A status: each tone draws its soft fill, border and text triplet. */
export const StatusTones: Story = {
  render: (args) => (
    <div className="flex flex-wrap gap-2">
      <Badge {...args} variant="ok">
        Passing
      </Badge>
      <Badge {...args} variant="warn">
        Waiting
      </Badge>
      <Badge {...args} variant="info">
        Running
      </Badge>
      <Badge {...args} variant="destructive">
        Failed
      </Badge>
      <Badge {...args} variant="purple">
        Queued
      </Badge>
    </div>
  ),
};

/** A phase or step tag: square corners, mono digits. */
export const PhaseTag: Story = {
  args: { children: "P2", font: "mono", shape: "square", variant: "outline" },
};

/** A status with an icon: `data-icon` tightens the padding on the icon's side. */
export const WithIcon: Story = {
  args: {
    children: (
      <>
        <CheckIcon data-icon="inline-start" />
        Merged
      </>
    ),
    variant: "ok",
  },
};
