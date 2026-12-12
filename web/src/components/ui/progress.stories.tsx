import type { Meta, StoryObj } from "@storybook/react-vite";
import { Progress, ProgressLabel, ProgressValue } from "@/components/ui/progress";

const meta = {
  title: "UI/Progress",
  component: Progress,
  args: { value: 40 },
  render: (args) => (
    <Progress {...args} className="w-72">
      <ProgressLabel>Uploading</ProgressLabel>
      <ProgressValue />
    </Progress>
  ),
} satisfies Meta<typeof Progress>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A task whose share done is known; the label names it, the value states it. */
export const Default: Story = {};

/** The finished state, kept on screen until the result replaces it. */
export const Complete: Story = { args: { value: 100 } };

/** Progress of unknown length: `value={null}` slides an indeterminate bar. */
export const Indeterminate: Story = { args: { value: null } };
