import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, fn, waitFor, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { ConfirmDialog } from "./ConfirmDialog";

const meta = {
  title: "Organisms/ConfirmDialog",
  component: ConfirmDialog,
  args: {
    open: false,
    onOpenChange: fn(),
    onConfirm: fn(),
    title: "Remove the plugin?",
    description: "omp uninstalls it for every omp you run. Its skills stop loading in sessions.",
    confirmLabel: "Remove",
    destructive: true,
  },
  render: (args) => {
    const [open, setOpen] = useState(false);
    return (
      <>
        <Button onClick={() => setOpen(true)} variant="outline">
          Remove plugin
        </Button>
        <ConfirmDialog
          {...args}
          onConfirm={() => {
            args.onConfirm();
            setOpen(false);
          }}
          onOpenChange={setOpen}
          open={open}
        />
      </>
    );
  },
} satisfies Meta<typeof ConfirmDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A destructive confirmation: Cancel is the safe way out, the red button does it. */
export const Destructive: Story = {
  play: async ({ args, canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Remove plugin" }));
    const body = within(canvasElement.ownerDocument.body);
    const dialog = await body.findByRole("alertdialog", { name: "Remove the plugin?" });
    await waitFor(() => expect(dialog).toBeVisible());
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove" }));
    await expect(args.onConfirm).toHaveBeenCalledOnce();
  },
};

/** A plain confirmation, with its own Cancel word. */
export const Plain: Story = {
  args: {
    cancelLabel: "Keep it",
    confirmLabel: "Start new",
    destructive: false,
    title: "Start a new conversation?",
    description: "Lead loses its context: it starts over from its brief.",
  },
};

/** While the action runs the confirming button shows a spinner and both stay focusable. */
export const Pending: Story = {
  args: { pending: true },
  render: (args) => <ConfirmDialog {...args} open />,
};

/** Extra content under the description. */
export const WithDetail: Story = {
  args: { size: "sm" },
  render: (args) => (
    <ConfirmDialog {...args} open>
      <p className="rounded-md bg-muted px-3 py-2 text-sm">The row that will be deleted.</p>
    </ConfirmDialog>
  ),
};
