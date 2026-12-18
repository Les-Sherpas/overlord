import { NO_VOCAB } from "@overlord/api/vocab";
import { usePanel } from "@overlord/core/panel/context";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { WorkspacePage } from "./WorkspacePage";

/** Shows what `openAsk` does on this page: it opens the head's Questions list, never a surface of its own. */
function AskPointer() {
  const { project } = usePanel();
  return <p className="text-sm">Workspace {project}: asks open in the Questions list.</p>;
}

const meta = {
  title: "Templates/Workspace/WorkspacePage",
  component: WorkspacePage,
  args: {
    children: <AskPointer />,
    hrefOf: () => "#",
    open: fn(),
    project: "/test/workspace",
    vocab: NO_VOCAB,
  },
} satisfies Meta<typeof WorkspacePage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A workspace list page's frame: the panel context, with asks pointed at the Questions list. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByText(/asks open in the Questions list/u)).toBeVisible();
  },
};
