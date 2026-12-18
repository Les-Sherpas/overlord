import type { Meta, StoryObj } from "@storybook/react-vite";
import { MeterBar } from "./MeterBar";

const meta = {
  title: "Atoms/MeterBar",
  component: MeterBar,
  args: { className: "h-1.5 w-48", share: 0.42 },
} satisfies Meta<typeof MeterBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Part filled, in the primary hue. */
export const Default: Story = {};

/** Over its budget: the warn fill. */
export const Over: Story = { args: { fillClassName: "bg-warn", share: 1 } };

/** The usage gauge: the fill takes the text's colour, the track a faint wash of it. */
export const CurrentColour: Story = {
  args: { className: "h-1.5 w-16 bg-foreground/10", fillClassName: "bg-current", share: 0.66 },
  render: (args) => (
    <span className="inline-flex items-center gap-1.5 font-semibold text-ok text-xs">
      <MeterBar {...args} />
      66% left
    </span>
  ),
};

/** Empty and full. */
export const Ends: Story = {
  render: (args) => (
    <div className="flex flex-col gap-2">
      <MeterBar {...args} share={0} />
      <MeterBar {...args} share={1} />
    </div>
  ),
};
