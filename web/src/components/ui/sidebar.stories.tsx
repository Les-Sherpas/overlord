import type { Meta, StoryObj } from "@storybook/react-vite";
import { CpuIcon, HomeIcon, InboxIcon, SettingsIcon } from "lucide-react";
import type * as React from "react";
import { expect } from "storybook/test";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSkeleton,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  SidebarProvider,
  SidebarRail,
  SidebarTrigger,
} from "@/components/ui/sidebar";

const PAGES = [
  { count: 0, icon: HomeIcon, label: "Home" },
  { count: 3, icon: InboxIcon, label: "Inbox" },
  { count: 1, icon: CpuIcon, label: "Processes" },
];

function Shell({ children, ...props }: React.ComponentProps<typeof Sidebar>) {
  return (
    <SidebarProvider defaultOpen={true}>
      <Sidebar {...props}>
        <SidebarHeader>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton size="lg">Acme</SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarHeader>
        <SidebarContent>{children}</SidebarContent>
        <SidebarFooter>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton tooltip="Settings">
                <SettingsIcon />
                <span>Settings</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarFooter>
        <SidebarRail />
      </Sidebar>
      <SidebarInset>
        <header className="flex h-12 items-center gap-2 border-b px-3">
          <SidebarTrigger />
          <span className="text-sm">Home</span>
        </header>
        <div className="p-4 text-sm">Page content</div>
      </SidebarInset>
    </SidebarProvider>
  );
}

function Pages() {
  return (
    <SidebarGroup>
      <SidebarGroupLabel>Pages</SidebarGroupLabel>
      <SidebarGroupContent>
        <SidebarMenu>
          {PAGES.map((page) => (
            <SidebarMenuItem key={page.label}>
              <SidebarMenuButton isActive={page.label === "Home"} tooltip={page.label}>
                <page.icon />
                <span>{page.label}</span>
              </SidebarMenuButton>
              {page.count > 0 ? <SidebarMenuBadge>{page.count}</SidebarMenuBadge> : null}
            </SidebarMenuItem>
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

const meta = {
  title: "UI/Sidebar",
  component: Sidebar,
  parameters: { layout: "fullscreen" },
  render: (args) => (
    <Shell {...args}>
      <Pages />
    </Shell>
  ),
} satisfies Meta<typeof Sidebar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The app's navigation rail; the trigger collapses it off the screen. */
export const Default: Story = {
  play: async ({ canvasElement, userEvent }) => {
    const rail = canvasElement.querySelector("[data-slot=sidebar][data-state]");
    // The rail and the trigger share the name "Toggle sidebar"; only the trigger toggles.
    const trigger = canvasElement.querySelector<HTMLElement>("[data-slot=sidebar-trigger]");
    await expect(rail).toHaveAttribute("data-state", "expanded");
    if (trigger) {
      await userEvent.click(trigger);
    }
    await expect(rail).toHaveAttribute("data-state", "collapsed");
  },
};

/** Collapses to its icons, each named by a tooltip, rather than off the screen. */
export const IconCollapsible: Story = { args: { collapsible: "icon" } };

/** Floats inside the page with its own border and shadow. */
export const Floating: Story = { args: { variant: "floating" } };

/** Pages with child pages, nested one level. */
export const Nested: Story = {
  render: (args) => (
    <Shell {...args}>
      <SidebarGroup>
        <SidebarGroupLabel>Settings</SidebarGroupLabel>
        <SidebarGroupContent>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton>
                <SettingsIcon />
                <span>General</span>
              </SidebarMenuButton>
              <SidebarMenuSub>
                <SidebarMenuSubItem>
                  <SidebarMenuSubButton href="/settings/profile" isActive={true}>
                    Profile
                  </SidebarMenuSubButton>
                </SidebarMenuSubItem>
                <SidebarMenuSubItem>
                  <SidebarMenuSubButton href="/settings/passkeys">Passkeys</SidebarMenuSubButton>
                </SidebarMenuSubItem>
              </SidebarMenuSub>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarGroupContent>
      </SidebarGroup>
    </Shell>
  ),
};

/** The menu's shape while its pages load. */
export const Loading: Story = {
  render: (args) => (
    <Shell {...args}>
      <SidebarGroup>
        <SidebarGroupContent>
          <SidebarMenu>
            {["a", "b", "c"].map((key) => (
              <SidebarMenuItem key={key}>
                <SidebarMenuSkeleton showIcon={true} />
              </SidebarMenuItem>
            ))}
          </SidebarMenu>
        </SidebarGroupContent>
      </SidebarGroup>
    </Shell>
  ),
};
