import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Gate } from "./Gate";

const meta = {
  title: "Templates/Gate",
  component: Gate,
  args: {
    title: "Sign in to Overlord",
    description: "Use the passkey you enrolled on this device.",
    children: <Button>Sign in with a passkey</Button>,
  },
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof Gate>;

export default meta;
type Story = StoryObj<typeof meta>;

/** A page shown before any session: the brand, the page's title, its instructions, then its action. */
export const Default: Story = {
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Sign in to Overlord" })).toBeVisible();
  },
};

/** A footer under the action, for the fallback. */
export const WithFooter: Story = {
  args: {
    children: (
      <>
        <Input aria-label="Name" placeholder="Name" />
        <Button>Continue</Button>
      </>
    ),
    footer: <p>Lost your device? Ask the owner to enrol a new passkey.</p>,
    title: "Enrol a passkey",
  },
};

/** A card that replaces another in place: its heading takes focus so a screen reader reads it. */
export const FocusedHeading: Story = {
  args: { focusHeading: true },
  play: async ({ canvas }) => {
    await expect(canvas.getByRole("heading", { name: "Sign in to Overlord" })).toHaveFocus();
  },
};
