import type { Meta, StoryObj } from "@storybook/react-vite";
import { InstallApp } from "./InstallApp";

const meta = {
  title: "Molecules/Settings/InstallApp",
  component: InstallApp,
  decorators: [(Story) => <div className="w-[min(52rem,95vw)]">{Story()}</div>],
} satisfies Meta<typeof InstallApp>;

export default meta;
type Story = StoryObj<typeof meta>;

/** How to install from this browser (Storybook's browser offers no install prompt). */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
