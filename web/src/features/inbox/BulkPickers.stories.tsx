import type { Meta, StoryObj } from "@storybook/react-vite";
import { MoreHorizontalIcon } from "lucide-react";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { withPanel } from "../../../.storybook/app";
import { BulkPickers, BulkSubmenus } from "./BulkPickers";

const meta = {
  args: { menuSide: "bottom", onLevel: fn(), onState: fn() },
  component: BulkPickers,
  decorators: [withPanel],
  title: "Molecules/Inbox/BulkPickers",
} satisfies Meta<typeof BulkPickers>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The selection bar's Priority and State. */
export const Default: Story = {};

/** State open: no value checked, since a selection holds several. */
export const StateOpen: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /State/u }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
};

/** The same in the dark. */
export const StateOpenDark: Story = { ...StateOpen, globals: { theme: "dark" } };

/** A phone's More menu: Priority and State as submenus. */
export const PhoneSubmenus: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "More" }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  render: (args) => (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button aria-label="More" size="control" iconOnly variant="outline">
            <MoreHorizontalIcon aria-hidden="true" />
          </Button>
        }
      />
      <DropdownMenuContent align="start" className="w-56">
        <BulkSubmenus onLevel={args.onLevel} onState={args.onState} />
      </DropdownMenuContent>
    </DropdownMenu>
  ),
};
