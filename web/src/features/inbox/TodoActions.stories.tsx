import { COMMITMENT, DECISION } from "@overlord/api/testing/followups";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { TODO } from "./fixtures";
import { TodoActions } from "./TodoActions";

const meta = {
  args: { onLeave: fn(), onStay: fn(), todo: TODO, variant: "row" },
  component: TodoActions,
  decorators: [
    withPanel,
    (Story) => (
      <div className="w-full max-w-sm p-4">
        <Story />
      </div>
    ),
  ],
  title: "Organisms/Inbox/TodoActions",
} satisfies Meta<typeof TodoActions>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A row's `⋯`, closed. */
export const Row: Story = {};

/** The row's menu open: Actions, then Mark as. */
export const RowOpen: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button"));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
};

/** The same in the dark. */
export const RowOpenDark: Story = { ...RowOpen, globals: { theme: "dark" } };

/** With follow-ups to act on: their answers head the menu. */
export const RowWithFollowups: Story = {
  ...RowOpen,
  args: { todo: { ...TODO, followups: [DECISION, COMMITMENT] } },
};

/** The side panel's: the groups as stacked buttons, Hand off the primary one. */
export const Panel: Story = { args: { variant: "panel" } };
