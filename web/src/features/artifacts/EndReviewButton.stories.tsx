import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { EndReviewButton } from "./EndReviewButton";

const meta = {
  args: { onEnd: fn(), pending: false },
  component: EndReviewButton,
  title: "Molecules/Artifacts/EndReviewButton",
} satisfies Meta<typeof EndReviewButton>;

export default meta;
type Story = StoryObj<typeof meta>;

/** End review, asked twice: the first press arms it, the second ends the review. */
export const TwoPresses: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await userEvent.click(canvas.getByRole("button"));
    await expect(args.onEnd).not.toHaveBeenCalled();
    await userEvent.click(canvas.getByRole("button"));
    await expect(args.onEnd).toHaveBeenCalledOnce();
  },
};

/** Ending: the button waits. */
export const Pending: Story = { args: { pending: true } };

/** The dark theme. */
export const IdleDark: Story = { globals: { theme: "dark" } };
