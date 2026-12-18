import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { StatSegment, StatStrip } from "./StatStrip";

const meta = {
  title: "Molecules/StatStrip",
  component: StatStrip,
  args: {
    label: "Tasks pulse",
    lead: "5 open tasks",
    children: (
      <>
        <StatSegment count={0} label="down" tone="destructive" />
        <StatSegment count={2} label="stuck" tone="warn" />
        <StatSegment count={1} label="asking you" tone="info" />
        <StatSegment count={2} label="working" tone="ok" />
      </>
    ),
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof StatStrip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A class with nothing in it draws nothing: "down" is absent. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getAllByRole("listitem")).toHaveLength(3);
  },
};

/** A note after the segments, for a calm tally. */
export const WithNote: Story = {
  args: {
    lead: "2 open tasks",
    note: <span>nothing is stuck</span>,
    children: <StatSegment count={2} label="working" tone="ok" />,
  },
};

/** On a phone the strip drops its frame and stays one line. */
export const Bare: Story = { args: { bare: true } };
