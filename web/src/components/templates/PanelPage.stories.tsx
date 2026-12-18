import { NO_VOCAB } from "@overlord/api/vocab";
import { usePanel } from "@overlord/core/panel/context";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { PanelPage } from "./PanelPage";

/** A row that asks the panel for a word before it acts, as a page's actions do. */
function RenameRow() {
  const { prompt } = usePanel();
  return (
    <Button
      onClick={() =>
        prompt({
          act: (values) => ({ label: `Rename to ${values.name}`, run: async () => undefined }),
          confirm: "Rename",
          fields: [{ label: "Name", name: "name" }],
          title: "Rename the session",
        })
      }
      variant="outline"
    >
      Rename
    </Button>
  );
}

const meta = {
  title: "Templates/PanelPage",
  component: PanelPage,
  args: {
    children: <RenameRow />,
    hrefOf: () => "#",
    open: fn(),
    openAsk: fn(),
    project: "/test/workspace",
    vocab: NO_VOCAB,
  },
} satisfies Meta<typeof PanelPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What every workspace list page shares: the panel's context for its rows, and the prompt an action asks through. */
export const Default: Story = {
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Rename" }));
    const dialog = await within(canvasElement.ownerDocument.body).findByRole("dialog", {
      name: "Rename the session",
    });
    await expect(dialog).toBeVisible();
  },
};
