import type { Meta, StoryObj } from "@storybook/react-vite";
import { LevelBars } from "@/components/atoms/LevelBars";

const meta = {
  title: "Atoms/LevelBars",
  component: LevelBars,
  args: { count: 3, filled: 2 },
  argTypes: { count: { control: "inline-radio", options: [3, 4] } },
} satisfies Meta<typeof LevelBars>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Three bars, as a todo's priority draws them: two of three filled is medium. */
export const Three: Story = {};

/** Every fill of three, in the tones the Inbox gives them: none, low receding, medium, high in the warn hue. */
export const ThreeLevels: Story = {
  render: (args) => (
    <div className="flex items-center gap-3 text-xs">
      <LevelBars {...args} className="text-subtle-foreground" filled={0} />
      <LevelBars {...args} className="text-subtle-foreground" filled={1} />
      <LevelBars {...args} className="text-muted-foreground" filled={2} />
      <LevelBars {...args} className="text-warn" filled={3} />
    </div>
  ),
};

/** Four bars, larger, as a note's importance draws them. */
export const Four: Story = {
  args: { className: "size-4", count: 4, filled: 3 },
};
