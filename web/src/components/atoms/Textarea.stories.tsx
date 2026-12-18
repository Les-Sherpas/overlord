import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Textarea } from "@/components/atoms/Textarea";

const meta = {
  title: "Atoms/Textarea",
  component: Textarea,
  args: { "aria-label": "Message", className: "w-80", placeholder: "Write a message" },
} satisfies Meta<typeof Textarea>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Free text over several lines; it grows with its content. */
export const Default: Story = {
  play: async ({ canvas, userEvent }) => {
    const box = canvas.getByRole("textbox", { name: "Message" });
    await userEvent.type(box, "First line{enter}Second line");
    await expect(box).toHaveValue("First line\nSecond line");
  },
};

/** Text that cannot change here. */
export const Disabled: Story = { args: { defaultValue: "Sent at 10:42", disabled: true } };
