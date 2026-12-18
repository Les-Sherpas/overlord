import type { Meta, StoryObj } from "@storybook/react-vite";
import { withDock } from "../../../.storybook/dock";
import { DockToggle } from "./DockToggle";

const meta = {
  component: DockToggle,
  decorators: [withDock],
  parameters: { dock: { folded: true } },
  title: "Molecules/Dock/DockToggle",
} satisfies Meta<typeof DockToggle>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The dock folded: the page head's button that shows it again. */
export const Folded: Story = {};

/** The dark theme. */
export const FoldedDark: Story = { globals: { theme: "dark" } };
