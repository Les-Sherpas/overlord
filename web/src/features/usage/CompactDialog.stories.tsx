import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { CompactDialog } from "./CompactDialog";

const meta = {
  title: "Organisms/Usage/CompactDialog",
  component: CompactDialog,
  args: {
    compact: { ask: "", compacting: false, confirm: fn(), setAsk: fn() },
    session: "LumpyLavoisier",
  },
} satisfies Meta<typeof CompactDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Summarise asked from the footer: the plain yes. */
export const Ask: Story = {};

/** `/compact` with instructions: what the summary keeps. */
export const WithInstructions: Story = {
  args: {
    compact: {
      ask: "the open questions on the login redirect",
      compacting: false,
      confirm: fn(),
      setAsk: fn(),
    },
  },
};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };
