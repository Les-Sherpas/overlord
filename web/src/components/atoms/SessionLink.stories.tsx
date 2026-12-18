import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPanel } from "../../../.storybook/app";
import { SessionLink } from "./SessionLink";

const meta = {
  title: "Atoms/SessionLink",
  component: SessionLink,
  args: { session: "Lead", children: "Lead" },
  decorators: [withPanel],
} satisfies Meta<typeof SessionLink>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A session's name as a link to its chat: a plain click opens it in the app, a modified click is the browser's. */
export const Default: Story = {};

/** The focus ring is the panel's one focus language. */
export const Styled: Story = {
  args: { className: "text-sm font-medium underline-offset-4 hover:underline" },
};
