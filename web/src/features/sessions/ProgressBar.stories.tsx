import type { Meta, StoryObj } from "@storybook/react-vite";
import { ConfidenceInfo, ProgressBar } from "./ProgressBar";

const meta = {
  title: "Molecules/Sessions/ProgressBar",
  component: ProgressBar,
  args: { confidence: 0.8, progress: 0.42 },
} satisfies Meta<typeof ProgressBar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 42% at confidence 80%: solid to 32, lighter to 42, the plausible range to 52. */
export const Default: Story = {};

/** Sure of it: a thin band. */
export const HighConfidence: Story = { args: { confidence: 0.95 } };

/** Unsure: the band spans most of the bar. */
export const LowConfidence: Story = { args: { confidence: 0.2, progress: 0.5 } };

/** Nothing known of the confidence: ±50 points, clipped to the bar. */
export const NoConfidence: Story = { args: { confidence: 0, progress: 0.9 } };

/** A watcher behind or failing. */
export const Warn: Story = { args: { tone: "warn" } };

/** A last state nothing updates. */
export const Held: Story = { args: { tone: "held" } };

/** A bar that has not started draws no marker. */
export const Zero: Story = { args: { progress: 0 } };

/** The info icon beside the panel's bar: why the watcher is as sure as it is, on hover, tap or Enter. */
export const WithConfidenceInfo: Story = {
  render: (args) => (
    <span className="inline-flex items-center gap-1">
      <ProgressBar {...args} />
      <ConfidenceInfo
        confidence={args.confidence}
        progress={args.progress}
        reason="The turns name the file and the failing test."
      />
    </span>
  ),
};
