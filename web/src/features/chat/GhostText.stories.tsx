import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { withReading } from "../../../.storybook/frame";
import { GhostText } from "./GhostText";

const meta = {
  args: { onAccept: fn(), text: "Rebase #742 onto main and rerun the gate" },
  component: GhostText,
  decorators: [
    withReading("wide"),
    (Story) => (
      <div className="relative h-10 rounded-lg border bg-card px-3 py-2">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/GhostText",
} satisfies Meta<typeof GhostText>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The suggested next message in the empty box, Tab to take it; a touch screen gets a button at its end instead. */
export const Suggested: Story = {};

/** A suggestion longer than the box ends on an ellipsis before the key. */
export const Long: Story = {
  args: {
    text: "Check the logout path for the same ordering bug, then open one pull request with both fixes and their tests",
  },
};

/** The dark theme. */
export const SuggestedDark: Story = { globals: { theme: "dark" } };
