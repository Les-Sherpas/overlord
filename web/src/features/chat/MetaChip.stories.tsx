import type { Meta, StoryObj } from "@storybook/react-vite";
import { BrainIcon } from "lucide-react";
import { ChipChevron, ChipValue, MetaChip } from "./MetaChip";

const meta = {
  args: {
    children: (
      <>
        <ChipValue>claude-sonnet-4-5</ChipValue>
        <BrainIcon aria-hidden="true" className="size-3 text-muted-foreground" />
        <ChipValue>medium</ChipValue>
        <ChipChevron />
      </>
    ),
    label: "Model: claude-sonnet-4-5. Thinking: medium.",
  },
  component: MetaChip,
  decorators: [
    (Story) => (
      <div className="@container flex w-96">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/MetaChip",
} satisfies Meta<typeof MetaChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The neutral chip: a chosen model. */
export const Plain: Story = {};

/** Mimic's auto router picks: the accent fill. */
export const Auto: Story = { args: { tone: "auto" } };

/** A fallback provider served: the info fill. */
export const Fallback: Story = { args: { tone: "fallback" } };

/** The dark theme, every tone. */
export const TonesDark: Story = {
  globals: { theme: "dark" },
  render: (args) => (
    <div className="flex gap-2">
      <MetaChip {...args} />
      <MetaChip {...args} tone="auto" />
      <MetaChip {...args} tone="fallback" />
    </div>
  ),
};
