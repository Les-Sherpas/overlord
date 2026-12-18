import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { withPanel } from "../../../.storybook/app";
import { AskChip } from "./AskChip";
import { rowOf, SNAPSHOT } from "./fixtures";

const ROW = rowOf("fix-login");
const [ASK] = SNAPSHOT.asks;

const meta = {
  title: "Molecules/Sessions/AskChip",
  component: AskChip,
  args: { row: ROW },
  decorators: [withPanel],
} satisfies Meta<typeof AskChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One pending ask: the chip opens it. */
export const OneAsk: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: /^Asks you/u }));
    await expect(within(canvasElement).getByText("Asks you")).toBeTruthy();
  },
};

/** Three pending asks: the count, and the oldest opens. */
export const SeveralAsks: Story = {
  args: { row: { ...ROW, asks: ASK === undefined ? [] : [ASK, ASK, ASK] } },
};

/** No ask: nothing drawn. */
export const NoAsk: Story = { args: { row: { ...ROW, asks: [] } } };
