import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { RailLinkCounts } from "./RailLinkCounts";

const meta = {
  args: { alarm: 2, count: 5 },
  component: RailLinkCounts,
  decorators: [
    (Story) => (
      <SidebarProvider className="min-h-0 bg-sidebar p-4">
        <span className="flex w-56 items-center gap-2 text-sm text-sidebar-foreground">
          Tasks
          <Story />
        </span>
      </SidebarProvider>
    ),
  ],
  title: "Molecules/Shell/RailLinkCounts",
} satisfies Meta<typeof RailLinkCounts>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A neutral count, then the danger pill for the sessions needing attention. */
export const CountAndAlarm: Story = {};

/** The neutral count alone. */
export const CountOnly: Story = { args: { alarm: 0 } };

/** The warn pill: asks waiting on the user, as the home item draws them. */
export const AsksWaiting: Story = { args: { alarm: 1, count: null, pill: "warn" } };

/** Words in place of the digits for a screen reader. */
export const Words: Story = { args: { words: "5 running, 2 need you" } };

/** The dark theme. */
export const CountAndAlarmDark: Story = { globals: { theme: "dark" } };
