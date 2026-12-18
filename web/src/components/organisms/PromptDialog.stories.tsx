import type { Prompt } from "@overlord/core/panel/context";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, waitFor, within } from "storybook/test";
import { PromptDialog } from "./PromptDialog";

const PROMPT: Prompt = {
  act: (values) => ({ label: `Rename to ${values.name}`, run: async () => undefined }),
  confirm: "Rename",
  description: "The new name shows everywhere at once.",
  fields: [{ label: "Name", name: "name" }],
  title: "Rename the session",
};

const meta = {
  title: "Organisms/PromptDialog",
  component: PromptDialog,
  args: { act: fn(), onClose: fn(), prompt: PROMPT },
} satisfies Meta<typeof PromptDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Pressed with a field empty, the button says which one and moves focus to it; filled, it runs the action. */
export const OneField: Story = {
  play: async ({ args, canvasElement, userEvent }) => {
    const body = within(canvasElement.ownerDocument.body);
    const dialog = await body.findByRole("dialog", { name: "Rename the session" });
    await waitFor(() => expect(dialog).toBeVisible());
    await userEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
    await expect(within(dialog).getByLabelText(/Name/u)).toHaveFocus();
    await userEvent.type(within(dialog).getByLabelText(/Name/u), "Scout");
    await userEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
    await expect(args.act).toHaveBeenCalledOnce();
    await expect(args.onClose).toHaveBeenCalled();
  },
};

/** Several fields, one of them multi-line. */
export const SeveralFields: Story = {
  args: {
    prompt: {
      ...PROMPT,
      confirm: "Pin",
      fields: [
        { label: "Title", name: "title" },
        { label: "Note", multiline: true, name: "note" },
      ],
      title: "Pin a note",
    },
  },
};

/** A plain confirmation: no field. */
export const NoFields: Story = {
  args: { prompt: { ...PROMPT, confirm: "Stop it", fields: [], title: "Stop this session?" } },
};
