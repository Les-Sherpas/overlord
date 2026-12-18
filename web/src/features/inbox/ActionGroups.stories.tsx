import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen, userEvent, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { withPanel } from "../../../.storybook/app";
import { ActionGroups, ActionMenuItems, PhoneMore, PrimaryPair } from "./ActionGroups";
import { HANDLERS } from "./fixtures";

const meta = {
  args: { handlers: HANDLERS },
  component: ActionGroups,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-full max-w-md p-4">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Inbox/ActionGroups",
} satisfies Meta<typeof ActionGroups>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The selection bar's groups in a line: Actions, then Mark as, Stale disabled with its reason. */
export const Inline: Story = {};

/** The side panel's groups, stacked, Hand off the primary button. */
export const Stacked: Story = { args: { primary: true, stacked: true } };

/** The same in the dark. */
export const StackedDark: Story = { ...Stacked, globals: { theme: "dark" } };

/** Postpone open: its windows. */
export const PostponeOpen: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Postpone/u }));
    await expect(await screen.findByRole("menuitem", { name: /1 day/u })).toBeVisible();
  },
};

/** A phone's pair under the panel: Done and Postpone, each half the width. */
export const PhonePair: Story = {
  render: (args) => (
    <div className="flex gap-2">
      <PrimaryPair handlers={args.handlers} stretch />
    </div>
  ),
};

/** A phone's More: the rest of the actions, each with what it does under it. */
export const PhoneMoreOpen: Story = {
  globals: { viewport: { value: "mobile1" } },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /More/u }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  render: (args) => <PhoneMore handlers={args.handlers} handOff />,
};

/** A row's `⋯` menu: the same entries as menu items. */
export const RowMenu: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Actions" }));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
  render: (args) => (
    <DropdownMenu>
      <DropdownMenuTrigger render={<Button variant="outline">Actions</Button>} />
      <DropdownMenuContent align="start" className="w-60">
        <ActionMenuItems handlers={args.handlers} />
      </DropdownMenuContent>
    </DropdownMenu>
  ),
};
