import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { ErrorBoundary } from "./ErrorBoundary";

function Broken(): never {
  throw new Error("a malformed payload");
}

const meta = {
  title: "Organisms/ErrorBoundary",
  component: ErrorBoundary,
  parameters: { layout: "padded" },
} satisfies Meta<typeof ErrorBoundary>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A region whose render throws: the boundary says so with a retry instead of blanking the app. */
export const RegionFailed: Story = {
  args: { label: "page", children: <Broken /> },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "The page failed to load" })).toBeVisible();
    await expect(canvas.getByRole("alert")).toHaveTextContent("a malformed payload");
  },
};

/** The root boundary, with no region to name. */
export const RootFailed: Story = { args: { children: <Broken /> } };

/** Nothing thrown: the children draw as they are. */
export const Healthy: Story = { args: { children: <p className="text-sm">All good.</p> } };
