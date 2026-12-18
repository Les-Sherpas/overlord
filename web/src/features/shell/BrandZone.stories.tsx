import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  Sidebar,
  SidebarContent,
  SidebarHeader,
  SidebarProvider,
} from "@/components/organisms/Sidebar";
import { BrandZone, RAIL_HEAD } from "./BrandZone";

/** The head as the shell draws it: open or folded to the icon rail (`parameters.open: false`). */
const meta = {
  args: { project: "/test/workspace", workspace: "Perso" },
  component: BrandZone,
  decorators: [
    (Story, { parameters }) => (
      <SidebarProvider className="min-h-64" defaultOpen={parameters.open !== false}>
        <Sidebar collapsible="icon">
          <SidebarHeader className={RAIL_HEAD}>
            <Story />
          </SidebarHeader>
          <SidebarContent />
        </Sidebar>
      </SidebarProvider>
    ),
  ],
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Molecules/Shell/BrandZone",
} satisfies Meta<typeof BrandZone>;

export default meta;
type Story = StoryObj<typeof meta>;

export const NamedWorkspace: Story = {};

/** No name: the project key stands in above the product's name. */
export const KeyedWorkspace: Story = { args: { workspace: undefined } };

/** A long name truncates on one line, as every rail item does; the fold control keeps its place. */
export const LongWorkspaceName: Story = {
  args: { workspace: "A workspace whose owner typed a very long name indeed" },
};

/** Folded to the icon rail: the mark alone, the button that unfolds the rail. */
export const Collapsed: Story = { parameters: { open: false } };
