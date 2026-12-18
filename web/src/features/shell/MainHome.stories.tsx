import type { MainState } from "@overlord/core/shell/mainState";
import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  Sidebar,
  SidebarContent,
  SidebarGroup,
  SidebarGroupContent,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuItem,
  SidebarProvider,
} from "@/components/organisms/Sidebar";
import { BrandZone, RAIL_HEAD } from "./BrandZone";
import { MainHome } from "./MainHome";

const IDLE: MainState = { asks: 0, name: "SquishyLeavitt", state: "Idle", tone: "idle" };

/** The home as the shell draws it: the rail's first item under its head, open or folded (`parameters.open: false`). */
const meta = {
  args: { active: false, main: IDLE, mainWord: "Lead", project: "/test/workspace" },
  component: MainHome,
  decorators: [
    (Story, { parameters }) => (
      <SidebarProvider className="min-h-64" defaultOpen={parameters.open !== false}>
        <Sidebar collapsible="icon">
          <SidebarHeader className={RAIL_HEAD}>
            <BrandZone project="/test/workspace" workspace="Brisk Harbor" />
          </SidebarHeader>
          <SidebarContent>
            <SidebarGroup>
              <SidebarGroupContent>
                <SidebarMenu>
                  <SidebarMenuItem>
                    <Story />
                  </SidebarMenuItem>
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          </SidebarContent>
        </Sidebar>
      </SidebarProvider>
    ),
  ],
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Molecules/Shell/MainHome",
} satisfies Meta<typeof MainHome>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Idle: Story = {};

export const Working: Story = { args: { main: { ...IDLE, state: "Working", tone: "working" } } };

export const NotRunning: Story = {
  args: { main: { ...IDLE, state: "Not running", tone: "down" } },
};

export const AsksWaiting: Story = { args: { main: { ...IDLE, asks: 2 } } };

/** No main session yet: the name falls back to the word alone. */
export const NoMainSession: Story = {
  args: { main: { asks: 0, name: null, state: "None yet", tone: "idle" } },
};

/** On the main session's chat: the accent fill, as any current rail item. */
export const OnTheChat: Story = { args: { active: true, main: { ...IDLE, asks: 2 } } };

/** Folded to the icon rail: the dot on the icon, the asks in its corner. */
export const Collapsed: Story = {
  args: { main: { ...IDLE, asks: 2 } },
  parameters: { open: false },
};

export const CollapsedWorking: Story = {
  args: { main: { ...IDLE, state: "Working", tone: "working" } },
  parameters: { open: false },
};

export const CollapsedNotRunning: Story = {
  args: { main: { ...IDLE, state: "Not running", tone: "down" } },
  parameters: { open: false },
};
