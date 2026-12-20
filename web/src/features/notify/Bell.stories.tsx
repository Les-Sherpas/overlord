import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarMenu, SidebarMenuItem, SidebarProvider } from "@/components/organisms/Sidebar";
import { postFailure, postNotice } from "@/lib/notify";
import { DOCK_API, withDock } from "../../../.storybook/dock";
import { withNotices } from "../../../.storybook/notify";
import { NotifyBell } from "./Bell";

/** Two unread notices: a failure, then an agent's FYI. */
function unread() {
  postFailure("Couldn't send", "The network dropped the request.", { area: "Chat" });
  postNotice({
    area: "PRs",
    cause: "agent",
    kind: "info",
    session: "Ann",
    title: "Opened PR #1204",
  });
}

const meta = {
  args: { variant: "header" },
  component: NotifyBell,
  decorators: [
    (Story, { args }) =>
      args.variant === "rail" ? (
        <SidebarProvider className="min-h-0 w-56 bg-sidebar p-2">
          <SidebarMenu>
            <SidebarMenuItem>
              <Story />
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarProvider>
      ) : (
        <Story />
      ),
    withNotices,
    withDock,
  ],
  parameters: { api: DOCK_API },
  title: "Molecules/Notify/Bell",
} satisfies Meta<typeof NotifyBell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A phone's page header: the bell, nothing unread. */
export const Header: Story = {};

/** With unread notices and the snapshot's open asks: the count turns purple. */
export const HeaderUnread: Story = { parameters: { notices: unread } };

/** In the rail at the desk. */
export const Rail: Story = { args: { variant: "rail" }, parameters: { notices: unread } };

/** The dark theme. */
export const HeaderUnreadDark: Story = {
  globals: { theme: "dark" },
  parameters: { notices: unread },
};
