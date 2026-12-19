import type { Meta, StoryObj } from "@storybook/react-vite";
import { PlusIcon, SlidersHorizontalIcon } from "lucide-react";
import { fn } from "storybook/test";
import { HeaderToolButton } from "./HeaderToolButton";

const meta = {
  args: { icon: <PlusIcon />, label: "Add schedule", onClick: fn(), primary: true },
  component: HeaderToolButton,
  title: "Molecules/Table/HeaderToolButton",
} satisfies Meta<typeof HeaderToolButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A toolbar 800px wide: the label on the primary fill. */
export const Full: Story = {
  decorators: [
    (Story) => (
      <div className="@container/toolbar flex w-[800px] gap-2 p-4">
        <Story />
      </div>
    ),
  ],
};

/** A toolbar 400px wide: the header icon button's box, the plus in the primary tone (never the fill's own colour). */
export const Compact: Story = {
  decorators: [
    (Story) => (
      <div className="@container/toolbar flex w-[400px] gap-2 p-4">
        <Story />
      </div>
    ),
  ],
};

/** A secondary tool: the outline in full, the same box compact. */
export const Secondary: Story = {
  args: { icon: <SlidersHorizontalIcon />, label: "Mark seen", primary: false },
  decorators: Compact.decorators ?? [],
};
