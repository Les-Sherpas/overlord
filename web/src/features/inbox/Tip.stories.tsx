import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, screen, userEvent, waitFor, within } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Tip } from "./Tip";

const meta = {
  args: {
    children: <Button variant="outline">Hand off</Button>,
    text: "Give it to the main session, which works on it and tells you when it is done.",
  },
  component: Tip,
  title: "Molecules/Inbox/Tip",
} satisfies Meta<typeof Tip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** At rest: the entry alone. */
export const Default: Story = {};

/** Hovered a second: its explanation beside it. */
export const Shown: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.hover(within(canvasElement).getByRole("button", { name: "Hand off" }));
    await waitFor(() => expect(screen.getByRole("tooltip")).toBeVisible(), { timeout: 3000 });
  },
};

/** Above the entry, as under the side panel's buttons. */
export const ShownAbove: Story = { ...Shown, args: { side: "top" } };

/** `hidden`: kept closed, as Postpone's while its windows are open. */
export const Hidden: Story = { ...Default, args: { hidden: true } };
