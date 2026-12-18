import type { Meta, StoryObj } from "@storybook/react-vite";
import { NotLive } from "./NotLive";

const meta = {
  component: NotLive,
  title: "Molecules/Chat/NotLive",
} satisfies Meta<typeof NotLive>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The desk header's words while the chat's stream is down; the reason is its tooltip. */
export const Paused: Story = {};

/** The dark theme. */
export const PausedDark: Story = { globals: { theme: "dark" } };
