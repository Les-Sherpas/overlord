import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Details } from "./Details";

const REASON =
  "overlordd refused the request: 409 Conflict\n  slot #452 is called (expires 14:32:10Z)\n  revoke the call first with:\n  overlord merge revoke 452 --repo Les-Sherpas/overlord";

const meta = {
  args: { text: REASON },
  component: Details,
  decorators: [
    (Story) => (
      <div className="grid w-96">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Notify/Details",
} satisfies Meta<typeof Details>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Folded: the raw reason behind Details. */
export const Folded: Story = {};

/** Opened: monospace, scrolling past its height, with Copy. */
export const Open: Story = {
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(canvas.getByText("Details"));
    await expect(canvas.getByRole("button", { name: /Copy/u })).toBeVisible();
  },
};

/** The dark theme. */
export const OpenDark: Story = { ...Open, globals: { theme: "dark" } };
