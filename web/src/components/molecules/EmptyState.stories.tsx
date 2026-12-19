import type { Meta, StoryObj } from "@storybook/react-vite";
import { InboxIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { EmptyState } from "./EmptyState";

const meta = {
  title: "Molecules/EmptyState",
  component: EmptyState,
  args: {
    icon: <InboxIcon />,
    title: "No artifacts yet",
    description:
      "Reports, documents and pictures the sessions publish appear here, the newest on top.",
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof EmptyState>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A list page with no row: an icon, a title and what to do about it. */
export const Default: Story = {};

/** With the one action that fills the page. */
export const WithAction: Story = {
  args: { action: <Button variant="outline">Clear the filters</Button>, title: "No match" },
};
