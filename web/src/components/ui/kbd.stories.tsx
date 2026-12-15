import type { Meta, StoryObj } from "@storybook/react-vite";
import { Kbd } from "@/components/ui/kbd";

const meta = {
  title: "UI/Kbd",
  component: Kbd,
  args: { children: "Esc" },
} satisfies Meta<typeof Kbd>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One key named in help text or a tooltip. */
export const Default: Story = {};
