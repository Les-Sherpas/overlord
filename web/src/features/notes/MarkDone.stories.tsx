import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { MarkDone } from "./MarkDone";

const [PIN] = snapshotOf(fixture).status?.pins ?? [];
if (PIN === undefined) {
  throw new Error("the snapshot fixture pins nothing");
}

const meta = {
  args: { pin: PIN },
  component: MarkDone,
  decorators: [withPanel],
  title: "Molecules/Notes/MarkDone",
} satisfies Meta<typeof MarkDone>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A pin's check: borderless, in the subtle tone, its name saying which pin it ends. */
export const Default: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** Pressed, it asks the panel to end the pin. */
export const Pressed: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Mark done: /u }));
    await expect(
      within(canvasElement).getByRole("button", { name: /^Mark done: /u }),
    ).toBeVisible();
  },
};
