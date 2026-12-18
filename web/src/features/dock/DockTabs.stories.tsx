import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { DOCK_API, withDock } from "../../../.storybook/dock";
import { DockTabs } from "./DockTabs";

const meta = {
  args: { edge: "fold" },
  component: DockTabs,
  decorators: [
    (Story) => (
      <div className="w-96 border">
        <Story />
      </div>
    ),
    withDock,
  ],
  parameters: { api: DOCK_API },
  title: "Organisms/Dock/DockTabs",
} satisfies Meta<typeof DockTabs>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The dock's head as a column: the tabs, the launcher, Fold at the outer edge. */
export const ColumnHead: Story = {
  play: async ({ canvas }) => {
    await expect(await canvas.findByRole("tablist")).toBeVisible();
  },
};

/** As a sheet: Close at the outer edge. */
export const SheetHead: Story = { args: { edge: "close" } };

/** The dark theme. */
export const ColumnHeadDark: Story = { globals: { theme: "dark" } };
