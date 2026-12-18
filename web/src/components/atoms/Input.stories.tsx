import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Input } from "@/components/atoms/Input";

const meta = {
  title: "Atoms/Input",
  component: Input,
  args: {
    "aria-label": "Email",
    className: "w-72",
    placeholder: "name@example.com",
    type: "email",
  },
} satisfies Meta<typeof Input>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A one-line value; typing updates it. */
export const Default: Story = {
  play: async ({ canvas, userEvent }) => {
    const input = canvas.getByRole("textbox", { name: "Email" });
    await userEvent.type(input, "ada@example.com");
    await expect(input).toHaveValue("ada@example.com");
  },
};

/** A value that cannot change here; muted fill, subtle text. */
export const Disabled: Story = { args: { defaultValue: "ada@example.com", disabled: true } };

/** A value that failed validation: border and ring turn destructive. */
export const Invalid: Story = { args: { "aria-invalid": true, defaultValue: "ada@" } };

/** A file picker. */
export const File: Story = { args: { "aria-label": "Attachment", type: "file" } };
