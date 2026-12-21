import { COMMITMENT, CREATE, DECISION } from "@overlord/api/testing/followups";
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
import { FollowupMenuItems } from "./FollowupMenuItems";
import { TODO } from "./fixtures";

const meta = {
  args: { onOpen: fn(), todo: { ...TODO, followups: [DECISION, COMMITMENT, CREATE] } },
  component: FollowupMenuItems,
  decorators: [withPanel],
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Actions" }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  render: (args) => (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button aria-label="Actions" size="control" iconOnly variant="outline">
            <MoreHorizontalIcon aria-hidden="true" />
          </Button>
        }
      />
      <DropdownMenuContent align="start" className="w-72">
        <FollowupMenuItems {...args} />
      </DropdownMenuContent>
    </DropdownMenu>
  ),
  title: "Molecules/Inbox/FollowupMenuItems",
} satisfies Meta<typeof FollowupMenuItems>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A row's menu with a question, a commitment and a calendar change: each answer an entry. */
export const Open: Story = {};

/** The same in the dark. */
export const OpenDark: Story = { globals: { theme: "dark" } };

/** A committed todo now done: Tell them it's done. */
export const TellDone: Story = {
  args: { todo: { ...TODO, commitment: "asked", followups: [COMMITMENT], state: "done" } },
};
