import type { Meta, StoryObj } from "@storybook/react-vite";
import { DOCK_API, DOCK_FRAME, withDock } from "../../../.storybook/dock";
import { DockFrame } from "./Dock";

const meta = {
  args: {
    children: (
      <div className="flex-1 p-6 text-sm text-muted-foreground">
        The page: the dock docks beside it and the page narrows once, at rest.
      </div>
    ),
  },
  component: DockFrame,
  decorators: [
    (Story) => (
      <div className={DOCK_FRAME}>
        <Story />
      </div>
    ),
    withDock,
  ],
  parameters: { api: DOCK_API, docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Templates/Dock/Dock",
} satisfies Meta<typeof DockFrame>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The page and the dock beside it, on its resident tab, the Dashboard. */
export const Column: Story = {};

/** Folded: the page alone, the page head's button brings the dock back. */
export const Folded: Story = { parameters: { dock: { folded: true } } };

/** A phone: the dock is a sheet over the page, closed until asked for. */
export const Sheet: Story = { globals: { viewport: { isRotated: false, value: "mobile1" } } };

/** The dark theme. */
export const ColumnDark: Story = { globals: { theme: "dark" } };
