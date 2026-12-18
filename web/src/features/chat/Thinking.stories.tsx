import type { Meta, StoryObj } from "@storybook/react-vite";
import { withReading } from "../../../.storybook/frame";
import { Thinking } from "./Thinking";

const meta = {
  args: {
    text: "The queue's rebase failed on its clone, not on a conflict: the ssh alias it names is gone from ~/.ssh/config. Rebase by hand, then re-enqueue.",
  },
  component: Thinking,
  decorators: [withReading("text")],
  title: "Molecules/Chat/Thinking",
} satisfies Meta<typeof Thinking>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
