import type { Meta, StoryObj } from "@storybook/react-vite";
import { Fact } from "./Fact";

const meta = {
  title: "Atoms/Fact",
  component: Fact,
  args: { children: "Ann", label: "Recorded by" },
  decorators: [
    (Story) => (
      <dl className="grid w-80 grid-cols-[max-content_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm">
        {Story()}
      </dl>
    ),
  ],
} satisfies Meta<typeof Fact>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One fact of a panel's grid. */
export const Default: Story = {};

/** A dialog's summary: a small label beside body text. */
export const Split: Story = {
  args: { children: "worker, orchestrator", label: "Roles", split: true },
};

/** A long value wraps anywhere, never past the grid. */
export const LongValue: Story = {
  args: {
    children: "https://example.com/a/very/long/url/with/no/break/points/0123456789abcdef0123456789",
    label: "Message",
  },
};
