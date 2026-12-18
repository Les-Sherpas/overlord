import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";
import { QueryWait, RouteError, RoutePending } from "./RouteError";

const meta = {
  title: "Organisms/RouteError",
  component: RouteError,
  args: {
    error: { error: "the store is locked" },
    info: { componentStack: "" },
    reset: fn(),
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof RouteError>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What a route draws when its loader's read fails or its render throws: overlordd's words and a retry. */
export const Failed: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "This page failed to load" })).toBeVisible();
    await expect(canvas.getByRole("alert")).toHaveTextContent("the store is locked");
  },
};

/** A page that is still loading: the shell stays drawn. */
export const Pending: Story = { render: () => <RoutePending /> };

/** A page whose read has no data yet and has not failed: it waits in place. */
export const WaitingForRead: Story = {
  render: () => <QueryWait query={{ error: null, isFetching: true, refetch: fn() }} />,
};

/** A page whose read failed: the failure and a retry that reads again, drawn in the page's own place. */
export const ReadFailed: Story = {
  render: () => (
    <QueryWait
      query={{ error: { error: "overlordd did not answer" }, isFetching: false, refetch: fn() }}
    />
  ),
};
