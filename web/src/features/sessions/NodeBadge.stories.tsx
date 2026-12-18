import type { Meta, StoryObj } from "@storybook/react-vite";
import { ONLINE_NODE, PARKED_NODE } from "./fixtures";
import { NodeBadge } from "./NodeBadge";

const meta = {
  title: "Molecules/Sessions/NodeBadge",
  component: NodeBadge,
  args: { node: ONLINE_NODE },
} satisfies Meta<typeof NodeBadge>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A node that answers: its name alone, the whole status line in its title. */
export const Online: Story = {};

/** A node gone silent: `node asleep`, still neutral. */
export const Asleep: Story = { args: { node: PARKED_NODE } };

/** A node whose access was revoked. */
export const Revoked: Story = { args: { node: { ...PARKED_NODE, parked: "revoked" } } };

/** A long node name cut to its column. */
export const Narrow: Story = {
  args: { className: "max-w-32", node: { ...ONLINE_NODE, name: "laptop-work-fpwffdbk-long" } },
};
