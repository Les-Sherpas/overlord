import type { Meta, StoryObj } from "@storybook/react-vite";
import { withDock } from "../../../.storybook/dock";
import { DockFullScreen } from "./DockFullScreen";

const meta = {
  component: DockFullScreen,
  decorators: [withDock],
  title: "Molecules/Dock/DockFullScreen",
} satisfies Meta<typeof DockFullScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A tab's Full screen; pressed, it says Side view. */
export const SideView: Story = {};

/** The dark theme. */
export const SideViewDark: Story = { globals: { theme: "dark" } };
