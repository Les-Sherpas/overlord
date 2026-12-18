import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/atoms/Popover";

const meta = {
  title: "Atoms/Popover",
  component: Popover,
} satisfies Meta<typeof Popover>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Details about the trigger that the reader asks for, without leaving the page. */
export const Default: Story = {
  render: (args) => (
    <Popover {...args}>
      <PopoverTrigger render={<Button variant="outline" />}>Details</PopoverTrigger>
      <PopoverContent>
        <PopoverTitle>Run 412</PopoverTitle>
        <PopoverDescription>Started 4 minutes ago on main.</PopoverDescription>
      </PopoverContent>
    </Popover>
  ),
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.click(canvas.getByRole("button", { name: "Details" }));
    const body = within(canvasElement.ownerDocument.body);
    const popup = await body.findByRole("dialog");
    await expect(popup).toHaveTextContent("Run 412");
  },
};
