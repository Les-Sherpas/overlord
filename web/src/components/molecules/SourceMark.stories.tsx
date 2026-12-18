import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { SourceMark, SourceMarks } from "./SourceMark";

const meta = {
  title: "Molecules/SourceMark",
  component: SourceMark,
  args: { channel: "slack" },
  parameters: { layout: "padded" },
} satisfies Meta<typeof SourceMark>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One channel's mark, with the workspace's uploaded icon when it has one (none here: the service's own logo). */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("img", { name: "Slack" })).toBeVisible();
  },
};

/** Left unnamed where a label beside it already names the source. */
export const Decorative: Story = { args: { decorative: true } };

/** A todo cited from several sources: the marks overlap, each still named. */
export const SeveralSources: Story = {
  render: () => <SourceMarks channels={["slack", "gmail-work", "whatsapp"]} />,
  play: async ({ canvas }) => {
    await expect(canvas.getAllByRole("img")).toHaveLength(3);
  },
};
