import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, screen, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { TODO } from "./fixtures";
import { StatePicker } from "./StatePicker";

const meta = {
  args: { onLeave: fn(), onStay: fn(), todo: TODO },
  component: StatePicker,
  decorators: [withPanel],
  title: "Molecules/Inbox/StatePicker",
} satisfies Meta<typeof StatePicker>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The State cell: the bracketed tag on a bare button. */
export const Cell: Story = {};

/** The side panel's chip. */
export const Chip: Story = { args: { variant: "chip" } };

/** Open: the open states, then the marks that close a todo in their colours. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button"));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
};

/** The same in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };

/** A todo an agent put in `ask`: the state first, disabled, saying why. */
export const SetElsewhere: Story = { ...Open, args: { todo: { ...TODO, state: "ask" } } };
