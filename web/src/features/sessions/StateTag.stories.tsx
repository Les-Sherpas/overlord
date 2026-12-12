import type { Meta, StoryObj } from "@storybook/react-vite";
import { StateTag } from "./tag";

const meta = {
  title: "Features/Sessions/StateTag",
  component: StateTag,
  args: { tag: "testing" },
} satisfies Meta<typeof StateTag>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A tag with no tone of its own: neutral. */
export const Neutral: Story = {};

/** One tag per tone: neutral, finished, a wait (neutral), stalled, failed. */
export const AllTones: Story = {
  render: () => (
    <div className="flex flex-wrap gap-2">
      {["implementing", "merged", "waiting review", "on hold", "ci failed"].map((tag) => (
        <StateTag key={tag} tag={tag} />
      ))}
    </div>
  ),
};

/** A session waiting on its own work: neutral, with a clock. The Status column draws its reason under the chip. */
export const Waiting: Story = { args: { tag: "waiting" } };

/** A session that cannot progress without someone else: warn, never red. */
export const Blocked: Story = { args: { tag: "blocked" } };

/** An old free-text state, cut to a narrow column. */
export const Truncated: Story = {
  args: { tag: "Working on the redirect guard" },
  render: (args) => (
    <div className="w-28">
      <StateTag {...args} />
    </div>
  ),
};
