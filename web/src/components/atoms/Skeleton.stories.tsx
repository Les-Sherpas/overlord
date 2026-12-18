import type { Meta, StoryObj } from "@storybook/react-vite";
import { Skeleton } from "@/components/atoms/Skeleton";

const meta = {
  title: "Atoms/Skeleton",
  component: Skeleton,
  args: { className: "h-4 w-48" },
} satisfies Meta<typeof Skeleton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One line of text still loading. */
export const Default: Story = {};

/** A row's shape while its data loads, so the layout does not jump when it arrives. */
export const Row: Story = {
  render: () => (
    <div className="flex items-center gap-3">
      <Skeleton className="size-8 rounded-full" />
      <div className="flex flex-col gap-2">
        <Skeleton className="h-4 w-40" />
        <Skeleton className="h-3 w-24" />
      </div>
    </div>
  ),
};
