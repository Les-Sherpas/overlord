import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { ErrorFallback } from "./ErrorFallback";

const meta = {
  title: "Molecules/ErrorFallback",
  component: ErrorFallback,
  args: { error: { error: "the store is locked" }, onRetry: fn() },
  parameters: { layout: "padded" },
} satisfies Meta<typeof ErrorFallback>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A page that failed to load: overlordd's own words and a retry. */
export const Default: Story = {
  play: async ({ args, canvas, userEvent }) => {
    await expect(canvas.getByRole("alert")).toHaveTextContent("the store is locked");
    await userEvent.click(canvas.getByRole("button", { name: "Try again" }));
    await expect(args.onRetry).toHaveBeenCalledOnce();
  },
};

/** The retry is disabled while the read runs again. */
export const Retrying: Story = { args: { retrying: true } };

/** A region's own title. */
export const Titled: Story = {
  args: { error: new Error("render failed"), title: "The page failed to load" },
};
