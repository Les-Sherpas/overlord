import type { Meta, StoryObj } from "@storybook/react-vite";
import { SectionHeading } from "./SectionHeading";

const meta = {
  title: "Atoms/SectionHeading",
  component: SectionHeading,
  args: { children: "Merge queue" },
} satisfies Meta<typeof SectionHeading>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A small uppercase heading over a block of rows. */
export const Default: Story = {};

/** With the primary-coloured `#` marker. */
export const Marker: Story = { args: { marker: true } };

/** Over a faint rule, for a section inside a panel. */
export const Rule: Story = { args: { rule: true } };

/** The smaller size and wide tracking a settings part title wears. */
export const PartTitle: Story = { args: { marker: true, size: "2xs", tracking: "wide" } };

/** Tones: the heading in the foreground ink, and in the tone that calls for the owner. */
export const Tones: Story = {
  render: () => (
    <div className="flex flex-col gap-2">
      <SectionHeading tone="foreground">Foreground</SectionHeading>
      <SectionHeading tone="muted">Muted</SectionHeading>
      <SectionHeading tone="attention">Needs you</SectionHeading>
    </div>
  ),
};
