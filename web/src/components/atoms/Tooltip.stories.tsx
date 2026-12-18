import type { Meta, StoryObj } from "@storybook/react-vite";
import { PlusIcon } from "lucide-react";
import { expect, waitFor, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";

const meta = {
  title: "Atoms/Tooltip",
  component: Tooltip,
} satisfies Meta<typeof Tooltip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The name of an icon-only control, shown on hover and on focus. */
export const Default: Story = {
  render: (args) => (
    <Tooltip {...args}>
      <TooltipTrigger render={<Button aria-label="Add a row" size="icon" variant="outline" />}>
        <PlusIcon />
      </TooltipTrigger>
      <TooltipContent>Add a row</TooltipContent>
    </Tooltip>
  ),
  play: async ({ canvas, canvasElement, userEvent }) => {
    await userEvent.hover(canvas.getByRole("button", { name: "Add a row" }));
    const body = within(canvasElement.ownerDocument.body);
    const popup = await body.findByText("Add a row", { selector: "[data-slot=tooltip-content]" });
    await waitFor(() => expect(popup).toBeVisible());
  },
};

/** Placed beside the trigger when above would cover what the reader needs. */
export const Side: Story = {
  render: (args) => (
    <Tooltip {...args}>
      <TooltipTrigger render={<Button variant="outline" />}>Usage</TooltipTrigger>
      <TooltipContent side="right">Requests in the last 7 days</TooltipContent>
    </Tooltip>
  ),
};
