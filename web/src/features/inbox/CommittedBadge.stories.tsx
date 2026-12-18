import type { Meta, StoryObj } from "@storybook/react-vite";
import { CommittedBadge } from "./CommittedBadge";

const meta = {
  args: { commitment: "asked" },
  component: CommittedBadge,
  title: "Molecules/Inbox/CommittedBadge",
} satisfies Meta<typeof CommittedBadge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Accepted what the sender asked: its handshake and word, the tooltip saying which. */
export const Asked: Story = {};

/** Said by the user themself. */
export const Made: Story = { args: { commitment: "made" } };

/** The same in the dark. */
export const AskedDark: Story = { globals: { theme: "dark" } };

/** `narrow` in a title cell under 24rem: the mark alone, its word to a screen reader. */
export const Narrow: Story = {
  args: { narrow: true },
  render: (args) => (
    <div className="@container/title w-48">
      <CommittedBadge {...args} />
    </div>
  ),
};
