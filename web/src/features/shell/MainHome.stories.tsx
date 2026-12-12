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
} from "@/components/ui/sidebar";
import { BrandZone, RAIL_HEAD } from "./BrandZone";
import { MainHome } from "./MainHome";

const IDLE: MainState = { asks: 0, name: "SquishyLeavitt", state: "Idle", tone: "idle" };

/** The home as the shell draws it: the rail's first item under its head, open or folded to its icons. */
function InRail({
  active,
  main,
  open,
  workspace,
}: {
  readonly active: boolean;
  readonly main: MainState;
  readonly open: boolean;
  readonly workspace: string;
}) {
  return (
    <SidebarProvider className="min-h-64" defaultOpen={open}>
      <Sidebar collapsible="icon">
        <SidebarHeader className={RAIL_HEAD}>
          <BrandZone project="/test/workspace" workspace={workspace} />
        </SidebarHeader>
        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                <SidebarMenuItem>
                  <MainHome active={active} main={main} mainWord="Lead" project="/test/workspace" />
                </SidebarMenuItem>
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
        </SidebarContent>
      </Sidebar>
    </SidebarProvider>
  );
}

const meta = {
  args: { active: false, main: IDLE, open: true, workspace: "Brisk Harbor" },
  component: InRail,
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Shell/MainHome",
} satisfies Meta<typeof InRail>;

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
export const Collapsed: Story = { args: { main: { ...IDLE, asks: 2 }, open: false } };

export const CollapsedWorking: Story = {
  args: { main: { ...IDLE, state: "Working", tone: "working" }, open: false },
};

export const CollapsedNotRunning: Story = {
  args: { main: { ...IDLE, state: "Not running", tone: "down" }, open: false },
};
