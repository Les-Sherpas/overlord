import type { Meta, StoryObj } from "@storybook/react-vite";
import { Thinking } from "./Thinking";

const meta = {
  args: {
    text: "The queue's rebase failed on its clone, not on a conflict: the ssh alias it names is gone from ~/.ssh/config. Rebase by hand, then re-enqueue.",
  },
  component: Thinking,
  decorators: [
    (Story) => (
      <div className="reading w-[min(40rem,90vw)]">
        <Story />
      </div>
    ),
  ],
  title: "Features/Chat/Thinking",
} satisfies Meta<typeof Thinking>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};
