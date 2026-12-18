import type { Meta, StoryObj } from "@storybook/react-vite";
import { BrainIcon } from "lucide-react";
import { fn } from "storybook/test";
import { FeatureOff } from "./FeatureOff";

const meta = {
  title: "Organisms/FeatureOff",
  component: FeatureOff,
  args: {
    icon: <BrainIcon />,
    title: "Memory is off",
    description: "Turn memory on to let sessions recall what earlier tickets found.",
    hrefOf: () => "#",
    open: fn(),
    settings: { search: { project: "/test/workspace", section: "memory" }, to: "/settings" },
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof FeatureOff>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A page whose feature is off: why, and the way to the setting that brings it back. */
export const Default: Story = {};

/** The button's own word. */
export const CustomLabel: Story = { args: { label: "Turn on in Settings" } };
