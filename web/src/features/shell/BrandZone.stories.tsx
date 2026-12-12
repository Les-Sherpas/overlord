import type { Meta, StoryObj } from "@storybook/react-vite";
import { Sidebar, SidebarContent, SidebarHeader, SidebarProvider } from "@/components/ui/sidebar";
import { BrandZone, RAIL_HEAD } from "./BrandZone";

/** The head as the shell draws it: open or folded to the icon rail, with a workspace named or only keyed. */
function InRail({
  open,
  workspace,
}: {
  readonly open: boolean;
  readonly workspace: string | undefined;
}) {
  return (
    <SidebarProvider className="min-h-64" defaultOpen={open}>
      <Sidebar collapsible="icon">
        <SidebarHeader className={RAIL_HEAD}>
          <BrandZone project="/test/workspace" workspace={workspace} />
        </SidebarHeader>
        <SidebarContent />
      </Sidebar>
    </SidebarProvider>
  );
}

const meta = {
  args: { open: true, workspace: "Perso" },
  component: InRail,
  parameters: { docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Shell/BrandZone",
} satisfies Meta<typeof InRail>;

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
export const Collapsed: Story = { args: { open: false } };
