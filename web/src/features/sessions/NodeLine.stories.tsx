import type { Meta, StoryObj } from "@storybook/react-vite";
import { ONLINE_NODE, PARKED_NODE } from "./fixtures";
import { NodeLine } from "./NodeLine";

const meta = {
  title: "Molecules/Sessions/NodeLine",
  component: NodeLine,
  args: { node: ONLINE_NODE, now: Date.now() },
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
} satisfies Meta<typeof NodeLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Where the session runs and its node's last load. */
export const Online: Story = {};

/** A parked node: since when, and its last load before it went silent. */
export const Parked: Story = { args: { node: PARKED_NODE } };
