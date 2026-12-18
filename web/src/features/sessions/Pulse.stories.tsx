import type { Meta, StoryObj } from "@storybook/react-vite";
import { SNAPSHOT } from "./fixtures";
import { Pulse } from "./Pulse";

const meta = {
  title: "Molecules/Sessions/Pulse",
  component: Pulse,
  args: { pulse: { asking: 1, down: 1, open: 9, stuck: 2, working: 3 }, vocab: SNAPSHOT.vocab },
} satisfies Meta<typeof Pulse>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Every class with a member, each in the tone its rows wear. */
export const Mixed: Story = {};

/** Nothing stuck: neutral words. */
export const Calm: Story = {
  args: { pulse: { asking: 0, down: 0, open: 4, stuck: 0, working: 4 } },
};

/** No open task. */
export const Empty: Story = {
  args: { pulse: { asking: 0, down: 0, open: 0, stuck: 0, working: 0 } },
};
