import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { rowOf, SNAPSHOT } from "./fixtures";
import { TaskMenu } from "./TaskMenu";

const meta = {
  title: "Molecules/Sessions/TaskMenu",
  component: TaskMenu,
  args: { asks: SNAPSHOT.asks, ticket: rowOf("fix-login").subject },
  decorators: [withPanel],
} satisfies Meta<typeof TaskMenu>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Opens the menu of the story's ticket. */
const openMenu: NonNullable<Story["play"]> = async ({ args, canvasElement }) => {
  await userEvent.click(
    within(canvasElement).getByRole("button", { name: `Actions for ${args.ticket.slug}` }),
  );
  await expect(await within(document.body).findByRole("menu")).toBeTruthy();
};

/** A ticket a session works, with a pending ask: the menu open. */
export const Open: Story = { play: openMenu };

/** A ticket nobody works yet: no verb for a session. */
export const NoSession: Story = {
  args: { asks: [], ticket: rowOf("docs-sweep").subject },
  play: openMenu,
};
