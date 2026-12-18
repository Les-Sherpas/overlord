import type { Meta, StoryObj } from "@storybook/react-vite";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { NoWorkspace } from "./NoWorkspace";

const meta = {
  args: { project: "/perso/garden", workspaces: [] },
  component: NoWorkspace,
  decorators: [
    // Every page sits in the shell's sidebar provider: its phone menu button reads it.
    (Story) => (
      <SidebarProvider className="min-h-0">
        <Story />
      </SidebarProvider>
    ),
  ],
  parameters: { layout: "padded" },
  title: "Organisms/Shell/NoWorkspace",
} satisfies Meta<typeof NoWorkspace>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The host records no workspace at all: only the setup link. */
export const FirstWorkspace: Story = {};

/** Others exist: each switches the page to it. */
export const OthersExist: Story = {
  args: {
    workspaces: [
      { key: "/perso/overlord", name: "Overlord" },
      { key: "/work/acme", name: null },
    ],
  },
};
