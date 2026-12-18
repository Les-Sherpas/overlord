import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { TODO } from "./fixtures";
import { LevelPicker } from "./LevelPicker";

const meta = {
  args: { todo: { ...TODO, level: "HIGH" } },
  component: LevelPicker,
  decorators: [withPanel],
  title: "Molecules/Inbox/LevelPicker",
} satisfies Meta<typeof LevelPicker>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The Priority cell: the badge on a bare button. */
export const Cell: Story = {};

/** No priority yet: the empty bars, a control to set one. */
export const None: Story = { args: { todo: { ...TODO, level: "NONE" } } };

/** The side panel's chip: its chevron always shown. */
export const Chip: Story = { args: { variant: "chip" } };

/** Open: every level, the current one checked. */
export const Open: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button"));
    await expect(await screen.findByRole("menu")).toBeVisible();
  },
};

/** The same in the dark. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };
