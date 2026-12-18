import type { Meta, StoryObj } from "@storybook/react-vite";
import { ErrorLine } from "@/components/atoms/ErrorLine";

const meta = {
  title: "Atoms/ErrorLine",
  component: ErrorLine,
  args: { children: "Couldn't save the schedule: the cron expression is invalid." },
} satisfies Meta<typeof ErrorLine>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A failure as one line, read out as it appears. */
export const Default: Story = {};

/** The small size, for a line under a field. */
export const Small: Story = { args: { size: "xs" } };

/** Muted, for a failure its heading or form already marks. */
export const Muted: Story = { args: { muted: true } };

/** `as="span"` inside a flex row or a sentence; `id` lets a field point at it with `aria-describedby`. */
export const InlineSpan: Story = { args: { as: "span", id: "name-error", size: "xs" } };
