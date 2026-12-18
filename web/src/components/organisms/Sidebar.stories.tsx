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
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  SidebarProvider,
  SidebarRail,
} from "@/components/organisms/Sidebar";

const PAGES = [
  { icon: HomeIcon, label: "Home" },
  { icon: InboxIcon, label: "Messages" },
  { icon: CpuIcon, label: "Processes" },
];

function Shell({
  children,
  defaultOpen = true,
  ...props
}: React.ComponentProps<typeof Sidebar> & { readonly defaultOpen?: boolean }) {
  return (
    <SidebarProvider defaultOpen={defaultOpen}>
      <Sidebar collapsible="icon" {...props}>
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
            </SidebarMenuItem>
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

const meta = {
  title: "Organisms/Sidebar",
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

/** The app's navigation rail, open: pages under a label, Settings in the foot, the rail's edge folds it to its icons. */
export const Default: Story = {
  play: async ({ canvasElement, userEvent }) => {
    const rail = canvasElement.querySelector("[data-slot=sidebar][data-state]");
    const edge = canvasElement.querySelector<HTMLElement>("[data-slot=sidebar-rail]");
    await expect(rail).toHaveAttribute("data-state", "expanded");
    if (edge) {
      await userEvent.click(edge);
    }
    await expect(rail).toHaveAttribute("data-state", "collapsed");
  },
};

/** Folded to its icons, each named by a tooltip. */
export const Collapsed: Story = {
  render: (args) => (
    <Shell {...args} defaultOpen={false}>
      <Pages />
    </Shell>
  ),
};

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
                  <SidebarMenuSubButton href="/settings/vault">Vault</SidebarMenuSubButton>
                </SidebarMenuSubItem>
              </SidebarMenuSub>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarGroupContent>
      </SidebarGroup>
    </Shell>
  ),
};
