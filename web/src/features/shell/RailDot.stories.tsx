import type { Meta, StoryObj } from "@storybook/react-vite";
import { HomeIcon } from "lucide-react";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { RailDot } from "./RailDot";

const meta = {
  args: { tone: "working" },
  component: RailDot,
  decorators: [
    (Story) => (
      <SidebarProvider className="min-h-0 bg-sidebar p-4">
        <span className="relative inline-flex size-4 text-sidebar-foreground">
          <HomeIcon aria-hidden="true" className="size-4" />
          <Story />
        </span>
      </SidebarProvider>
    ),
  ],
  title: "Molecules/Shell/RailDot",
} satisfies Meta<typeof RailDot>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The main session at work: the ok dot, pulsing. */
export const Working: Story = {};

/** Idle: the muted dot. */
export const Idle: Story = { args: { tone: "idle" } };

/** Its process gone: the danger dot. */
export const Down: Story = { args: { tone: "down" } };

/** The dark theme. */
export const WorkingDark: Story = { globals: { theme: "dark" } };
