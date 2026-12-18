import { Progress as ProgressPrimitive } from "@base-ui/react/progress";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { ProgressIndicator, ProgressTrack } from "@/components/atoms/ProgressTrack";

const meta = {
  title: "Atoms/ProgressTrack",
  component: ProgressTrack,
  args: { className: "w-72" },
  render: (args) => (
    <ProgressPrimitive.Root aria-label="Uploading" value={40}>
      <ProgressTrack {...args}>
        <ProgressIndicator />
      </ProgressTrack>
    </ProgressPrimitive.Root>
  ),
} satisfies Meta<typeof ProgressTrack>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A task whose share done is known; the indicator fills to it. The track and indicator sit in a base-ui `Progress.Root`. */
export const Default: Story = {};

/** The finished state, kept on screen until the result replaces it. */
export const Complete: Story = {
  render: (args) => (
    <ProgressPrimitive.Root aria-label="Uploaded" value={100}>
      <ProgressTrack {...args}>
        <ProgressIndicator />
      </ProgressTrack>
    </ProgressPrimitive.Root>
  ),
};

/** Progress of unknown length: `value={null}` slides an indeterminate bar. */
export const Indeterminate: Story = {
  render: (args) => (
    <ProgressPrimitive.Root aria-label="Working" value={null}>
      <ProgressTrack {...args}>
        <ProgressIndicator />
      </ProgressTrack>
    </ProgressPrimitive.Root>
  ),
};
