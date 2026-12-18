import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { withDock } from "../../../.storybook/dock";
import { CiteItem } from "./CiteItem";

const meta = {
  args: {
    item: {
      facts: ["Lead asks, 2h ago"],
      kind: "question",
      ref: "q2",
      title: "Billing v2 is merged. Deploy it to production now?",
    },
  },
  component: CiteItem,
  decorators: [withDock],
  title: "Molecules/Dashboard/CiteItem",
} satisfies Meta<typeof CiteItem>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Cite: the item goes to the main session's composer as a citation. */
export const Cite: Story = {};

/** The same in the dark. */
export const CiteDark: Story = { globals: { theme: "dark" } };

/** Pressed with the chat off screen: the citation waits for it and the page goes there. */
export const Pressed: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Cite/u }));
    await expect(within(canvasElement).getByRole("button")).toBeVisible();
  },
};

/** No main session yet: nothing is drawn. */
export const NoMain: Story = { parameters: { dock: { main: null } } };
