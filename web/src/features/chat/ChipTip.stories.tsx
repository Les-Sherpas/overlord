import type { Meta, StoryObj } from "@storybook/react-vite";
import { ChipTip } from "./ChipTip";

const meta = {
  args: {
    at: { left: 24, top: 64 },
    children: "skill answer-minecraft: Minecraft or Create mod questions",
    id: "tip",
  },
  component: ChipTip,
  decorators: [
    (Story) => (
      <div className="relative h-24 w-80 rounded-lg border bg-card">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Chat/ChipTip",
} satisfies Meta<typeof ChipTip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What the chip under the caret is, over its mark. */
export const OverAChip: Story = {};

/** Near the box's right edge: the tip never reaches past it. */
export const NearTheEdge: Story = { args: { at: { left: 260, top: 64 } } };

/** The dark theme. */
export const OverAChipDark: Story = { globals: { theme: "dark" } };
